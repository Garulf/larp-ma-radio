// SPDX-License-Identifier: GPL-3.0-or-later
//! Which of our stations the selection on the radio wheel is close to, so that they can be ready
//! before it gets there.

use std::time::{Duration, Instant};

const REACH: usize = 2;
/// How long after a step on the wheel the next one is still expected.
const BROWSING: Duration = Duration::from_secs(4);

/// The stations within reach, nearest first.
pub type Nearby = [Option<usize>; 2 * REACH];

/// Our stations are the last `ours` of the `ring` stations on the wheel, which goes round.
pub fn nearby(selected: usize, ring: usize, ours: usize) -> Nearby {
    let mut found = [None; 2 * REACH];
    if selected >= ring || ours > ring {
        return found;
    }
    let mut free = found.iter_mut();
    for distance in 1..=REACH.min(ring.saturating_sub(1)) {
        for index in [selected + distance, selected + ring - distance] {
            if let Some(station) = (index % ring).checked_sub(ring - ours)
                && let Some(slot) = free.next()
            {
                *slot = Some(station);
            }
        }
    }
    found
}

/// Tells browsing the wheel from listening to a station that happens to be beside ours.
#[derive(Default)]
pub struct Browsing {
    selected: Option<usize>,
    moved: Option<Instant>,
}

impl Browsing {
    pub fn step(&mut self, now: Instant, selected: usize, wheel_open: bool) -> bool {
        let before = self.selected.replace(selected);
        if before.is_some_and(|before| before != selected) || wheel_open {
            self.moved = Some(now);
        }
        self.moved.is_some_and(|moved| now.duration_since(moved) < BROWSING)
    }
}

#[cfg(test)]
mod tests;
