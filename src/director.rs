// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides which station to have on and whether it is heard.

use std::time::{Duration, Instant};

/// Passing a station on the way to another must not start it, unless it plays already.
const SETTLE: Duration = Duration::from_millis(300);
/// Music that nobody hears should not play on, so a silent station is soon let go.
const LINGER: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Director {
    connected: Option<usize>,
    silent_since: Option<Instant>,
    candidate: Option<(usize, Instant)>,
}

impl Director {
    /// The station to have on, and whether it is the one heard. `is_ready` says whether the station
    /// heard plays already.
    pub fn step(
        &mut self,
        now: Instant,
        heard: Option<usize>,
        is_ready: bool,
    ) -> (Option<usize>, bool) {
        let Some(heard) = heard else {
            self.candidate = None;
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) >= LINGER {
                self.connected = None;
            }
            return (self.connected, false);
        };
        self.silent_since = None;
        let known = self.connected == Some(heard) || is_ready;
        if !known && !self.settled_on(heard, now) {
            return (self.connected, false);
        }
        self.candidate = None;
        self.connected = Some(heard);
        (self.connected, true)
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
