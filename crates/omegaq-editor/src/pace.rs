// SPDX-License-Identifier: GPL-3.0-or-later
//! How long a key press takes until it is on the screen. Shown in the settings, to notice early when typing gets slow.

use std::time::Instant;

/// How many key presses are remembered.
const LAST: usize = 500;

#[derive(Default)]
pub struct Pace {
    pressed: Option<Instant>,
    /// The press changed a text, so it will be drawn.
    typed: bool,
    times: std::collections::VecDeque<f32>,
}

impl Pace {
    pub fn pressed(&mut self) {
        self.pressed = Some(Instant::now());
    }

    pub fn typed(&mut self) {
        self.typed = true;
    }

    pub fn drawn(&mut self) {
        let pressed = self.pressed.take();
        if let (true, Some(at)) = (std::mem::take(&mut self.typed), pressed) {
            self.add(at.elapsed().as_secs_f32() * 1000.);
        }
    }

    fn add(&mut self, ms: f32) {
        if self.times.len() == LAST {
            self.times.pop_front();
        }
        self.times.push_back(ms);
    }

    /// How many were measured, and the time that 95 of 100 stayed under; `None` when there are too few to say.
    pub fn summary(&self) -> Option<(usize, f32)> {
        let mut v: Vec<f32> = self.times.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        let at = v.len() * 95 / 100;
        (v.len() >= 20).then(|| Some((v.len(), *v.get(at)?)))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slow_ones_count() {
        let mut p = Pace::default();
        assert_eq!(p.summary(), None);
        for i in 0..700u16 {
            p.add(f32::from(i % 100));
        }
        let (n, ms) = p.summary().unwrap();
        assert_eq!(n, LAST);
        assert!((94. ..=96.).contains(&ms));
    }
}
