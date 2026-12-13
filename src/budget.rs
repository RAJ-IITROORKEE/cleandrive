//! The time budget of one run.
//!
//! An agent's tool call has a time limit of its own. A scan that is still
//! going when that limit passes is lost entirely, so a scan can be told to
//! stop by itself and report what it has seen so far.

use std::time::{Duration, Instant};

/// The moment after which no further folder or file is read.
#[derive(Clone, Copy)]
pub struct Deadline(Option<Instant>);

impl Deadline {
    /// No time limit.
    pub fn none() -> Self {
        Deadline(None)
    }

    /// `seconds` after `start`. Zero has already passed, which stops a walk
    /// after the first folder.
    pub fn after(start: Instant, seconds: u64) -> Self {
        Deadline(start.checked_add(Duration::from_secs(seconds)))
    }

    pub fn passed(self) -> bool {
        self.0.is_some_and(|end| Instant::now() >= end)
    }
}
