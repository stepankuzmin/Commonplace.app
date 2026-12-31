//! Saves canvases one after another on a thread of its own.

use super::Store;
use crate::book::{Canvas, ids};
use anyhow::Result;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

/// After a save failed, for example because the disk is full, the next try waits this long.
const RETRY: Duration = Duration::from_secs(2);

enum Job {
    /// The canvas as it is now, and whether only the place where the person was changed.
    Save(Box<Canvas>, bool),
    /// Which texts of the canvas may load pictures from the web.
    SaveLoads(Box<Canvas>),
    /// Puts a canvas into a file that the person has chosen.
    SaveTo(Box<Canvas>, PathBuf, mpsc::Sender<Result<()>>),
    /// The canvas is closed.
    Release(String),
    /// The person does not want the canvas.
    Delete(String),
    Flush(Option<String>, mpsc::Sender<Option<String>>),
}

/// Saves on its own thread, so that the canvas never waits for the disk.
#[derive(Clone)]
pub struct Saver {
    jobs: mpsc::Sender<Job>,
}

impl Saver {
    /// `report` gets the error of every save that failed, and none after one that worked.
    pub fn new(store: Store, report: impl Fn(Option<anyhow::Error>) + Send + 'static) -> Saver {
        let (jobs, received) = mpsc::channel();
        std::thread::Builder::new().name("saver".into()).spawn(move || run(&store, &received, report)).expect("a thread can start");
        Saver { jobs }
    }

    pub fn save(&self, canvas: Canvas, is_only_view: bool) {
        let _ = self.jobs.send(Job::Save(Box::new(canvas), is_only_view));
    }

    /// Queues the canvas now. The receiver gets the result when the file is written.
    pub fn save_to(&self, canvas: Canvas, path: PathBuf) -> mpsc::Receiver<Result<()>> {
        let (done, wait) = mpsc::channel();
        let _ = self.jobs.send(Job::SaveTo(Box::new(canvas), path, done));
        wait
    }

    /// Takes away the working copy of a closed canvas after its last save, if its file has everything.
    pub fn release(&self, id: &str) {
        let _ = self.jobs.send(Job::Release(id.to_string()));
    }

    pub fn delete(&self, id: &str) {
        let _ = self.jobs.send(Job::Delete(id.to_string()));
    }

    pub fn save_loads(&self, canvas: Canvas) {
        let _ = self.jobs.send(Job::SaveLoads(Box::new(canvas)));
    }

    /// Returns when everything is on disk, or the error that kept it from there.
    pub fn flush(&self) -> Option<String> {
        self.flush_for(None)
    }

    pub fn flush_for(&self, id: Option<String>) -> Option<String> {
        let (done, wait) = mpsc::channel();
        let _ = self.jobs.send(Job::Flush(id, done));
        wait.recv().unwrap_or_else(|_| Some("The thread that saves has ended.".into()))
    }
}

struct Pending {
    canvas: Box<Canvas>,
    only_view: bool,
    not_before: Instant,
}

fn run(store: &Store, jobs: &mpsc::Receiver<Job>, report: impl Fn(Option<anyhow::Error>)) {
    let mut waiting = HashMap::<String, Pending>::new();
    let save = |waiting: &mut HashMap<String, Pending>, only: Option<&str>, force: bool| {
        let mut failure = None;
        waiting.retain(|id, pending| {
            if only.is_some_and(|canvas| canvas != id) || (!force && pending.not_before > Instant::now()) {
                return true;
            }
            let canvas = &pending.canvas;
            // A view alone is only worth something beside its document.
            let result = if pending.only_view && store.exists(id) { store.save_view(id, &canvas.view_state) } else { store.save(canvas, &ids::now().into()) };
            if let Err(error) = result {
                // The next save writes all of it again.
                pending.only_view = false;
                pending.not_before = Instant::now() + RETRY;
                failure = Some(format!("{error:#}"));
                report(Some(error));
                return true;
            }
            report(None);
            false
        });
        failure
    };
    loop {
        let job = match waiting.values().map(|pending| pending.not_before).min() {
            None => jobs.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(next) => jobs.recv_timeout(next.saturating_duration_since(Instant::now())),
        };
        match job {
            Ok(Job::Save(canvas, is_only_view)) => {
                let before = waiting.get(&canvas.id);
                let only_view = is_only_view && before.is_none_or(|pending| pending.only_view);
                let not_before = before.map_or_else(Instant::now, |pending| pending.not_before);
                waiting.insert(canvas.id.clone(), Pending { canvas, only_view, not_before });
            }
            // Without this file the person is only asked again.
            Ok(Job::SaveLoads(canvas)) => drop(store.save_loads(&canvas)),
            Ok(Job::SaveTo(canvas, path, done)) => {
                let result = store.save_to(&canvas, &path);
                if result.is_ok() {
                    waiting.remove(&canvas.id);
                } else if let Some(pending) = waiting.get_mut(&canvas.id) {
                    pending.canvas = canvas;
                }
                let _ = done.send(result);
            }
            Ok(Job::Release(id)) => {
                if save(&mut waiting, Some(&id), true).is_none() {
                    let _ = store.release(&id);
                }
            }
            Ok(Job::Delete(id)) => {
                waiting.remove(&id);
                let _ = store.delete(&id);
            }
            Ok(Job::Flush(id, done)) => {
                let failure = save(&mut waiting, id.as_deref(), true);
                let _ = done.send(failure.or_else(|| Some(format!("{:#}", store.catch_up(&id?).err()?))));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => drop(save(&mut waiting, None, false)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return drop(save(&mut waiting, None, true)),
        }
    }
}
