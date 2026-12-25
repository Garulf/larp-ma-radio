// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides which station to be connected to and how loud it is.

use crate::scene::{Audible, Sound};
use std::time::{Duration, Instant};

/// Passing a station on the way to another must not open a connection, unless it has one already.
const SETTLE: Duration = Duration::from_millis(300);
/// Web Broadcast stops the music when nobody listens, so a silent station is soon let go.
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
    /// The station to be connected to, and what to play of it. `is_ready` says whether a station
    /// has a connection.
    pub fn step(
        &mut self,
        now: Instant,
        heard: Option<Audible>,
        is_ready: impl Fn(usize) -> bool,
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
        let known = self.connected == Some(heard.station) || is_ready(heard.station);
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
