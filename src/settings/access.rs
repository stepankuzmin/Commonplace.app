//! What may go to the web: the model while it answers, and the pictures of documents. The app asks before either does. What the person
//! allows until they quit is only kept here, so the next start asks again.

use crate::book::loads::Loads;
use gpui::{App, Global};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

#[derive(Clone, Default)]
pub struct Access {
    /// Whether the model may use the web without asking. The threads of its answers look here too.
    web: Arc<AtomicBool>,
    pub images: Loads,
}

impl Global for Access {}

/// What the person allows or takes back for the whole app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Search,
    Images,
}

impl Access {
    /// Before anybody has allowed anything, nothing is there.
    pub fn of(cx: &App) -> Access {
        cx.try_global::<Access>().cloned().unwrap_or_default()
    }

    pub fn allows(&self, kind: Kind) -> bool {
        match kind {
            Kind::Search => self.web.load(Ordering::SeqCst),
            Kind::Images => self.images.has_all(),
        }
    }

    /// The part that the thread of an answer keeps an eye on.
    pub fn web(&self) -> Arc<AtomicBool> {
        self.web.clone()
    }
}

/// Allows something until the person quits, or asks again from now on. Every window follows.
pub fn set(kind: Kind, is_allowed: bool, cx: &mut App) {
    let access = cx.default_global::<Access>();
    match kind {
        Kind::Search => access.web.store(is_allowed, Ordering::SeqCst),
        Kind::Images => access.images.set_all(is_allowed),
    }
}
