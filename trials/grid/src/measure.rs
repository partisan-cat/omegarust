// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers gate A asks for: a key press, scrolling, memory.

use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Times(Vec<f32>);

impl Times {
    pub fn add(&mut self, d: Duration) {
        self.0.push(d.as_secs_f32() * 1000.);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// (middle, 95%, slowest) in ms.
    pub fn summary(&self) -> Option<(f32, f32, f32)> {
        let mut v = self.0.clone();
        v.sort_by(f32::total_cmp);
        let at = |p: usize| {
            v.get((v.len() * p / 100).min(v.len().saturating_sub(1)))
                .copied()
        };
        Some((at(50)?, at(95)?, *v.last()?))
    }

    pub fn words(&self) -> String {
        match self.summary() {
            Some((m, p, w)) => format!(
                "{m:.1} ms, 95% under {p:.1}, slowest {w:.1} ({} times)",
                self.len()
            ),
            None => "not measured yet".into(),
        }
    }
}

/// A scrolling test: how long each picture took to work out, and the time between two.
pub struct Scroll {
    pub started: Instant,
    pub last: Option<Instant>,
    pub between: Times,
    pub work: Times,
}

impl Scroll {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            last: None,
            between: Times::default(),
            work: Times::default(),
        }
    }
}

/// The program's memory in MB (what the Task Manager's "working set" shows).
pub fn memory_mb() -> Option<usize> {
    memory_stats::memory_stats().map(|m| m.physical_mem / 1_048_576)
}
