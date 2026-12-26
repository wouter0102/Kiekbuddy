//! How far the current long check is, and the way to stop it.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

#[derive(Default)]
pub struct TaskProgress {
    done: AtomicUsize,
    total: AtomicUsize,
    stops: AtomicU64,
}

impl TaskProgress {
    /// Begin a new task. The ticket tells whether it was stopped since.
    pub fn start(&self) -> u64 {
        self.done.store(0, Relaxed);
        self.total.store(0, Relaxed);
        self.stops.load(Relaxed)
    }

    pub fn expect(&self, total: usize) {
        self.total.store(total, Relaxed);
    }

    pub fn step(&self) {
        self.done.fetch_add(1, Relaxed);
    }

    pub fn stop(&self) {
        self.stops.fetch_add(1, Relaxed);
    }

    pub fn stopped(&self, ticket: u64) -> bool {
        self.stops.load(Relaxed) != ticket
    }

    /// Files handled and files in total (0 while still counting).
    pub fn counts(&self) -> (usize, usize) {
        (self.done.load(Relaxed), self.total.load(Relaxed))
    }
}
