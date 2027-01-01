// SPDX-License-Identifier: GPL-3.0-or-later
//! Which of the game's sound decoders play one of our stations. The game asks for every block of
//! every sound, so that must not wait for anything.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// More than the game streams at once.
const MOST: usize = 64;
const NO_DECODER: u64 = 0;
const NO_STATION: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tapped {
    /// The one whose sound is the station's.
    Station(usize),
    /// Another one of the same station that is about to end.
    Leftover,
}

pub struct Taps {
    taps: [Tap; MOST],
    end: AtomicUsize,
    /// Held while they change. How often they did tells which are the oldest.
    changes: Mutex<u64>,
}

struct Tap {
    decoder: AtomicU64,
    station: AtomicU32,
    changed: AtomicU64,
}

impl Tap {
    const fn free() -> Self {
        Self {
            decoder: AtomicU64::new(NO_DECODER),
            station: AtomicU32::new(NO_STATION),
            changed: AtomicU64::new(0),
        }
    }
}

impl Default for Taps {
    fn default() -> Self {
        Self::new()
    }
}

impl Taps {
    pub const fn new() -> Self {
        Self {
            taps: [const { Tap::free() }; MOST],
            end: AtomicUsize::new(0),
            changes: Mutex::new(0),
        }
    }

    pub fn find(&self, decoder: u64) -> Option<Tapped> {
        let station = self.tap(decoder)?.1.station.load(Ordering::Acquire);
        Some(match station {
            NO_STATION => Tapped::Leftover,
            station => Tapped::Station(station as usize),
        })
    }

    /// This decoder plays the station from now on.
    pub fn assign(&self, decoder: u64, station: usize) {
        let mut changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        *changes += 1;
        let oldest = || {
            self.taps.iter().enumerate().min_by_key(|(_, tap)| tap.changed.load(Ordering::Relaxed))
        };
        let Some((index, tap)) = self.tap(decoder).or_else(oldest) else { return };
        let end = self.end.load(Ordering::Relaxed);
        for other in &self.taps[..end] {
            if other.station.load(Ordering::Relaxed) == station as u32 {
                other.station.store(NO_STATION, Ordering::Release);
            }
        }
        tap.station.store(station as u32, Ordering::Release);
        tap.decoder.store(decoder, Ordering::Release);
        tap.changed.store(*changes, Ordering::Relaxed);
        if index >= end {
            self.end.store(index + 1, Ordering::Release);
        }
    }

    /// This decoder plays something else from now on.
    pub fn release(&self, decoder: u64) {
        if self.tap(decoder).is_none() {
            return;
        }
        let _changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((index, tap)) = self.tap(decoder) {
            tap.decoder.store(NO_DECODER, Ordering::Release);
            tap.station.store(NO_STATION, Ordering::Release);
            tap.changed.store(0, Ordering::Relaxed);
            if index + 1 == self.end.load(Ordering::Relaxed) {
                let mut end = index;
                while end > 0 && self.taps[end - 1].decoder.load(Ordering::Relaxed) == NO_DECODER {
                    end -= 1;
                }
                self.end.store(end, Ordering::Release);
            }
        }
    }

    fn tap(&self, decoder: u64) -> Option<(usize, &Tap)> {
        self.taps[..self.end.load(Ordering::Acquire)]
            .iter()
            .enumerate()
            .find(|(_, tap)| tap.decoder.load(Ordering::Acquire) == decoder)
    }
}

#[cfg(test)]
mod tests;
