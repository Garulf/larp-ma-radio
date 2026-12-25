// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides which station to have on and how loud it is.

use crate::scene::{Audible, Sound};
use std::time::{Duration, Instant};

/// Passing a station on the way to another must not start it, unless it plays already.
const SETTLE: Duration = Duration::from_millis(300);
/// Music that nobody hears should not play on, so a silent station is soon let go.
const LINGER: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Target {
    pub left: f32,
    pub right: f32,
    pub sound: Sound,
}

#[derive(Default)]
pub struct Director {
    connected: Option<usize>,
    silent_since: Option<Instant>,
    candidate: Option<(usize, Instant)>,
}

impl Director {
    /// The station to have on, and how it is heard. `is_ready` says whether the
    /// station heard plays already.
    pub fn step(
        &mut self,
        now: Instant,
        heard: Option<Audible>,
        is_ready: bool,
    ) -> (Option<usize>, Target) {
        let Some(heard) = heard else {
            self.candidate = None;
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) >= LINGER {
                self.connected = None;
            }
            return (self.connected, Target::default());
        };
        self.silent_since = None;
        let known = self.connected == Some(heard.station) || is_ready;
        if !known && !self.settled_on(heard.station, now) {
            return (self.connected, Target::default());
        }
        self.candidate = None;
        self.connected = Some(heard.station);
        let Audible { left, right, sound, .. } = heard;
        (self.connected, Target { left, right, sound })
    }

    fn settled_on(&mut self, station: usize, now: Instant) -> bool {
        match self.candidate {
            Some((candidate, since)) if candidate == station => now.duration_since(since) >= SETTLE,
            _ => {
                self.candidate = Some((station, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
