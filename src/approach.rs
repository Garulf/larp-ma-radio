// SPDX-License-Identifier: GPL-3.0-or-later
//! Which of our stations the selection on the radio wheel is close to, so that they can be ready
//! before it gets there.

use std::time::{Duration, Instant};

const REACH: usize = 2;
/// How long after a step on the wheel the next one is still expected.
const BROWSING: Duration = Duration::from_secs(15);

/// The stations within reach, nearest first. A selected station is one of them, since the radio
/// itself only follows the selection a moment later.
pub type Nearby = [Option<usize>; 2 * REACH + 1];

/// Our stations are the last `ours` of the `ring` stations on the wheel, which goes round.
pub fn nearby(selected: usize, ring: usize, ours: usize) -> Nearby {
    let mut found = Nearby::default();
    if selected >= ring || ours > ring {
        return found;
    }
    let reach = REACH.min(ring - 1);
    let around = (1..=reach).flat_map(|steps| [selected + steps, selected + ring - steps]);
    let ours_among = |index: usize| (index % ring).checked_sub(ring - ours);
    let reachable = std::iter::once(selected).chain(around).filter_map(ours_among);
    for (slot, station) in found.iter_mut().zip(reachable) {
        *slot = Some(station);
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
    pub fn step(&mut self, now: Instant, selected: usize) -> bool {
        let before = self.selected.replace(selected);
        if before.is_some_and(|before| before != selected) {
            self.moved = Some(now);
        }
        self.moved.is_some_and(|moved| now.duration_since(moved) < BROWSING)
    }
}

#[cfg(test)]
mod tests;
