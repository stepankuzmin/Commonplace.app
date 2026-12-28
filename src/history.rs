//! Every finished change to the canvas, for undo and redo.
//! Each canvas has a log in the History folder, so its changes can still be undone after quitting.

use crate::document::{Record, new_id};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

type Records = Vec<Arc<Record>>;

/// Replaces the records `old`, which start at `at`, with `new`.
#[derive(Clone, PartialEq)]
struct Change {
    at: usize,
    old: Records,
    new: Records,
}

#[derive(Clone)]
struct Step {
    nodes: Vec<Change>,
    edges: Vec<Change>,
}

pub struct History {
    nodes: Records,
    edges: Records,
    steps: Vec<Step>,
    /// How many steps are done. The rest were undone and can be redone.
    position: usize,
    folder: PathBuf,
    log: PathBuf,
    /// The canvas before the first step, until the log has it.
    start: Option<Value>,
    writer: mpsc::Sender<Job>,
    problem: Arc<Mutex<Option<String>>>,
}

type Job = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;

fn differences(old: &[Arc<Record>], new: &[Arc<Record>]) -> Vec<Change> {
    let same = |a: &Arc<Record>, b: &Arc<Record>| Arc::ptr_eq(a, b) || a == b;
    if old.len() == new.len() {
        // Comparing place by place keeps the step small when a large group moves.
        return (0..old.len())
            .filter(|&i| !same(&old[i], &new[i]))
            .map(|i| Change { at: i, old: vec![old[i].clone()], new: vec![new[i].clone()] })
            .collect();
    }
    let start = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    vec![Change { at: start, old: old[start..old.len() - end].to_vec(), new: new[start..new.len() - end].to_vec() }]
}

fn apply(records: &mut Records, changes: &[Change], forward: bool) -> bool {
    for change in changes {
        let (from, to) = if forward { (&change.old, &change.new) } else { (&change.new, &change.old) };
        let range = change.at..change.at + from.len();
        if records.get(range.clone()) != Some(from) {
            return false;
        }
        records.splice(range, to.iter().cloned());
    }
    true
}

fn values(records: &[Arc<Record>]) -> Value {
    records.iter().map(|r| Value::Object((**r).clone())).collect()
}

fn records(value: &Value) -> Option<Records> {
    value.as_array()?.iter().map(|v| Some(Arc::new(v.as_object()?.clone()))).collect()
}

fn changes_to_json(changes: &[Change]) -> Value {
    changes.iter().map(|c| json!({"at": c.at, "old": values(&c.old), "new": values(&c.new)})).collect()
}

fn changes_from_json(value: &Value) -> Option<Vec<Change>> {
    let change = |v: &Value| {
        Some(Change { at: v.get("at")?.as_u64()? as usize, old: records(v.get("old")?)?, new: records(v.get("new")?)? })
    };
    value.as_array()?.iter().map(change).collect()
}

impl History {
    pub fn new(folder: PathBuf) -> Self {
        let (writer, jobs) = mpsc::channel::<Job>();
        let problem = Arc::new(Mutex::new(None));
        let report = problem.clone();
        std::thread::spawn(move || {
            for job in jobs {
                if let Err(error) = job() {
                    *report.lock().unwrap() = Some(format!("The undo history could not be saved. {error}"));
                }
            }
        });
        let start = Some(json!({"nodes": [], "edges": []}));
        Self { nodes: vec![], edges: vec![], steps: vec![], position: 0, log: unsaved(), folder, start, writer, problem }
    }

    /// The records as of the last step, for cards whose answer is still arriving.
    pub fn nodes(&self) -> &Records {
        &self.nodes
    }
    /// A failed write of the log, once.
    pub fn take_problem(&self) -> Option<String> {
        self.problem.lock().unwrap().take()
    }

    /// Turns everything that changed since the last step into a new one, which replaces the undone steps.
    pub fn record(&mut self, nodes: Records, edges: Records) -> bool {
        let step = Step { nodes: differences(&self.nodes, &nodes), edges: differences(&self.edges, &edges) };
        if step.nodes.is_empty() && step.edges.is_empty() {
            return false;
        }
        self.write(json!({"nodes": changes_to_json(&step.nodes), "edges": changes_to_json(&step.edges)}));
        self.add(step);
        (self.nodes, self.edges) = (nodes, edges);
        true
    }

    fn add(&mut self, step: Step) {
        self.steps.truncate(self.position);
        self.steps.push(step);
        self.position += 1;
    }

    /// Goes one step back or forward and returns the canvas at that point.
    pub fn travel(&mut self, forward: bool) -> Option<(Records, Records)> {
        if !self.shift(forward) {
            return None;
        }
        self.write(json!({"redo": forward}));
        Some((self.nodes.clone(), self.edges.clone()))
    }

    fn shift(&mut self, forward: bool) -> bool {
        let index = if forward { Some(self.position) } else { self.position.checked_sub(1) };
        let Some(step) = index.and_then(|i| self.steps.get(i)) else { return false };
        if !apply(&mut self.nodes, &step.nodes, forward) || !apply(&mut self.edges, &step.edges, forward) {
            return false;
        }
        self.position = if forward { self.position + 1 } else { self.position - 1 };
        true
    }

    /// Starts an empty history for a canvas.
    pub fn reset(&mut self, nodes: Records, edges: Records) {
        self.start = Some(json!({"nodes": values(&nodes), "edges": values(&edges)}));
        (self.nodes, self.edges, self.steps, self.position) = (nodes, edges, vec![], 0);
        self.log = unsaved();
    }

    fn log_for(&self, file: &Path) -> PathBuf {
        let path = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        let name: String = Sha256::digest(path.as_os_str().as_encoded_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        self.folder.join(name + ".jsonl")
    }

    /// Continues the history of a file that was just loaded. If another app changed the file, that is one step.
    pub fn open(&mut self, file: &Path) {
        self.finish();
        self.log = self.log_for(file);
        let Ok(text) = fs::read_to_string(&self.log) else { return };
        let (nodes, edges) = (self.nodes.clone(), self.edges.clone());
        if self.replay(&text).is_some() {
            self.start = None;
            self.record(nodes, edges);
        } else {
            // The log is damaged. The first new step replaces it.
            (self.nodes, self.edges, self.steps, self.position) = (nodes, edges, vec![], 0);
        }
    }

    fn replay(&mut self, text: &str) -> Option<()> {
        for (i, line) in text.lines().enumerate() {
            let entry: Value = serde_json::from_str(line).ok()?;
            if let Some(forward) = entry.get("redo").and_then(Value::as_bool) {
                self.shift(forward).then_some(())?;
            } else if i == 0 {
                (self.nodes, self.edges) = (records(entry.get("nodes")?)?, records(entry.get("edges")?)?);
            } else {
                let step = Step { nodes: changes_from_json(entry.get("nodes")?)?, edges: changes_from_json(entry.get("edges")?)? };
                (apply(&mut self.nodes, &step.nodes, true) && apply(&mut self.edges, &step.edges, true)).then_some(())?;
                self.add(step);
            }
        }
        Some(())
    }

    /// Takes the history along when the canvas is saved as another file.
    pub fn copy_to(&mut self, file: &Path) {
        let new = self.log_for(file);
        let old = std::mem::replace(&mut self.log, new.clone());
        self.queue(move || {
            let _ = fs::remove_file(&new);
            if old.exists() {
                fs::copy(&old, &new)?;
            }
            Ok(())
        });
    }

    /// Removes the history of a file that a new canvas replaces.
    pub fn forget(&mut self, file: &Path) {
        let log = self.log_for(file);
        self.queue(move || {
            if log.exists() {
                fs::remove_file(&log)?;
            }
            Ok(())
        });
    }

    /// Waits until the log is on disk.
    pub fn finish(&self) {
        let (done, wait) = mpsc::channel();
        self.queue(move || Ok(done.send(())?));
        let _ = wait.recv();
    }

    fn write(&mut self, entry: Value) {
        let (start, log) = (self.start.take(), self.log.clone());
        self.queue(move || {
            if let Some(start) = start {
                fs::write(&log, format!("{start}\n"))?;
            }
            fs::OpenOptions::new().append(true).open(&log)?.write_all(format!("{entry}\n").as_bytes())?;
            Ok(())
        });
    }

    fn queue(&self, job: impl FnOnce() -> anyhow::Result<()> + Send + 'static) {
        let folder = self.folder.clone();
        let _ = self.writer.send(Box::new(move || {
            fs::create_dir_all(folder)?;
            job()
        }));
    }
}

fn unsaved() -> PathBuf {
    std::env::temp_dir().join(new_id() + ".jsonl")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, x: i64) -> Arc<Record> {
        Arc::new(json!({"id": id, "x": x}).as_object().unwrap().clone())
    }

    #[test]
    fn undo_and_redo_survive_reopening_the_file() {
        let folder = std::env::temp_dir().join(new_id());
        fs::create_dir(&folder).unwrap();
        let file = folder.join("a.canvas");
        fs::write(&file, "").unwrap();
        let states = [vec![card("a", 0)], vec![card("a", 0), card("b", 1)], vec![card("a", 5), card("b", 6)], vec![card("b", 6)]];

        let mut history = History::new(folder.join("History"));
        history.reset(states[0].clone(), vec![]);
        history.open(&file);
        for state in &states[1..] {
            assert!(history.record(state.clone(), vec![]));
            assert!(!history.record(state.clone(), vec![]), "nothing changed");
        }
        assert_eq!(history.travel(false).unwrap().0, states[2]);
        history.finish();
        assert_eq!(history.take_problem(), None);

        let mut reopened = History::new(folder.join("History"));
        reopened.reset(states[2].clone(), vec![]);
        reopened.open(&file);
        assert_eq!((reopened.position, reopened.steps.len()), (2, 3));
        assert_eq!(reopened.travel(true).unwrap().0, states[3]);
        for state in states[..3].iter().rev() {
            assert_eq!(&reopened.travel(false).unwrap().0, state);
        }
        assert!(reopened.travel(false).is_none());

        // A change by another app while the canvas was closed becomes one step.
        let mut changed = History::new(folder.join("History"));
        reopened.finish();
        changed.reset(vec![card("z", 9)], vec![]);
        changed.open(&file);
        assert_eq!(changed.travel(false).unwrap().0, states[0]);
        changed.finish();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_canvas_without_a_file_has_a_history_that_moves_to_its_first_file() {
        let folder = std::env::temp_dir().join(new_id());
        let file = folder.join("a.canvas");
        let mut history = History::new(folder.clone());
        history.record(vec![card("a", 0)], vec![]);
        history.copy_to(&file);
        history.record(vec![card("a", 1)], vec![]);
        history.finish();
        assert_eq!(history.take_problem(), None);
        let mut reopened = History::new(folder.clone());
        reopened.reset(vec![card("a", 1)], vec![]);
        reopened.open(&file);
        assert_eq!(reopened.travel(false).unwrap().0, vec![card("a", 0)]);
        assert_eq!(reopened.travel(false).unwrap().0, vec![]);
        reopened.finish();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_new_step_replaces_undone_steps() {
        let mut history = History::new(std::env::temp_dir().join(new_id()));
        history.reset(vec![card("a", 0)], vec![]);
        history.record(vec![card("a", 1)], vec![]);
        history.travel(false);
        history.record(vec![card("a", 2)], vec![]);
        assert!(history.travel(true).is_none());
        assert_eq!(history.travel(false).unwrap().0, vec![card("a", 0)]);
        history.finish();
        let _ = fs::remove_file(&history.log);
        let _ = fs::remove_dir_all(&history.folder);
    }
}
