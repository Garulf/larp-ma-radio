// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a playlist a station that never stops: which song is on, and how far it is, follows from
//! the time of day alone. So it has moved on when the player comes back to it.

use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long Music Assistant lets a song overlap with the next, in seconds, unless told otherwise.
const CROSSFADE: f64 = 8.0;
/// Too little of a song to begin with it: finding a song takes the server up to ten seconds.
const LEAST_LEFT: f64 = 20.0;
const UNKNOWN_LENGTH: f64 = 180.0;
/// The queue gets this much at once, in seconds.
const PROGRAM: f64 = 4.0 * 3600.0;
/// The server refuses questions of more than a megabyte, and an entry can have some kilobytes.
const MOST_TRACKS: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// What the services that have it call it.
    pub ids: Vec<String>,
    /// 0 if it is not known.
    pub seconds: f64,
    /// The server's own description of it.
    pub entry: Value,
}

/// What a station plays in the next hours.
#[derive(Debug)]
pub struct Program(Vec<Airing>);

#[derive(Debug)]
struct Airing {
    start: f64,
    track: Track,
}

/// Seconds since 1970.
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |time| time.as_secs_f64())
}

impl Program {
    /// From the song on that is to be joined now, or none if the station has no songs. The server
    /// shows the first one before any is started.
    pub fn new(station: &str, tracks: &[Track], now: f64) -> Option<Self> {
        if tracks.is_empty() {
            return None;
        }
        let round_length: f64 = tracks.iter().map(Track::air_time).sum();
        let first_round = (now / round_length).floor();
        let mut start = first_round * round_length;
        let mut airings = Vec::new();
        for round in first_round as u64.. {
            for track in in_order(station, round, tracks) {
                let end = start + track.air_time();
                if end - now >= LEAST_LEFT {
                    airings.push(Airing { start, track: track.clone() });
                }
                if airings.len() == MOST_TRACKS || end > now + PROGRAM {
                    return Some(Self(airings));
                }
                start = end;
            }
        }
        None
    }

    /// The place of the song to join at this time and the second to join it at, unless the program
    /// is over.
    pub fn at(&self, now: f64) -> Option<(usize, u32)> {
        let end = |airing: &Airing| airing.start + airing.track.air_time();
        let index = self.0.iter().position(|airing| now < end(airing))?;
        let airing = &self.0[index];
        if end(airing) - now < LEAST_LEFT {
            return (index + 1 < self.0.len()).then_some((index + 1, 0));
        }
        let is_known = airing.track.seconds > 0.0;
        Some((index, if is_known { (now - airing.start) as u32 } else { 0 }))
    }

    pub fn entries(&self) -> Vec<Value> {
        self.0.iter().map(|airing| airing.track.entry.clone()).collect()
    }

    pub fn length(&self) -> usize {
        self.0.len()
    }

    /// Whether one of the songs goes by one of these names.
    pub fn has(&self, ids: &[String]) -> bool {
        self.0.iter().any(|airing| airing.track.ids.iter().any(|id| ids.contains(id)))
    }
}

impl Track {
    /// From its start to that of the next.
    fn air_time(&self) -> f64 {
        match self.seconds {
            known if known > 0.0 => (known - CROSSFADE).max(known / 2.0),
            _ => UNKNOWN_LENGTH,
        }
    }
}

/// Every song once, in an order of its own for every station and round.
fn in_order<'a>(station: &str, round: u64, tracks: &'a [Track]) -> Vec<&'a Track> {
    let mut order = shuffled(station, round, tracks);
    let last = round.checked_sub(1).and_then(|before| shuffled(station, before, tracks).pop());
    // With three songs or more this leaves the last one alone, which the next round relies on.
    if order.len() > 2 && last == Some(order[0]) {
        order.swap(0, 1);
    }
    order
}

fn shuffled<'a>(station: &str, round: u64, tracks: &'a [Track]) -> Vec<&'a Track> {
    let mut order: Vec<_> = tracks.iter().collect();
    order.sort_by_cached_key(|track| {
        let mut hasher = DefaultHasher::new();
        (station, round, &track.ids).hash(&mut hasher);
        hasher.finish()
    });
    order
}

#[cfg(test)]
mod tests;
