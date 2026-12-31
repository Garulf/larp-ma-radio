// SPDX-License-Identifier: GPL-3.0-or-later
//! More stations than the radio wheel has room for, build 1.0.2.1. Its page mixes up the pictures
//! with more than 30 tiles, so it gets 30, the ones around the selection. As the selection moves,
//! the tiles that are furthest from it change to the stations that come next.

use std::time::{Duration, Instant};

/// The most tiles that the wheel's page starts at the selected one of.
pub const SLOTS: usize = 30;

/// Which stations the wheel's tiles show. The tiles go round, and so do the stations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    stations: usize,
    /// The selection, which counts on where the stations begin again.
    centre: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub from: usize,
    pub to: usize,
}

impl Window {
    /// None when all stations have room.
    pub fn around(station: usize, stations: usize) -> Option<Self> {
        (stations > SLOTS).then(|| Self { stations, centre: (station % stations) as i64 })
    }

    pub fn station(&self, slot: usize) -> usize {
        let first = self.centre - SLOTS as i64 / 2;
        let place = first + (slot as i64 - first).rem_euclid(SLOTS as i64);
        place.rem_euclid(self.stations as i64) as usize
    }

    /// Follows the selection the short way round and says which tiles are to change.
    pub fn turn_to(&mut self, station: usize) -> Vec<Change> {
        let before = self.clone();
        let (stations, half) = (self.stations as i64, self.stations as i64 / 2);
        self.centre += (station as i64 - self.centre + half).rem_euclid(stations) - half;
        let slots = (0..SLOTS).map(|slot| (before.station(slot), self.station(slot)));
        slots.filter(|(from, to)| from != to).map(|(from, to)| Change { from, to }).collect()
    }
}

/// A script asks for all keys within a frame.
const LISTING: Duration = Duration::from_secs(1);

/// What the wheel's script gets to see of the stations, which it knows by their keys.
#[derive(Default)]
pub struct Wheel {
    /// The station of the radio that a script has last asked about.
    tuned: u32,
    listing: Option<Listing>,
    open: Option<(Window, Vec<u32>)>,
}

/// A script that has asked for the count, and will ask for each key from the first to the last.
struct Listing {
    since: Instant,
    keys: Vec<u32>,
    last: Option<usize>,
}

impl Wheel {
    pub const fn new() -> Self {
        Self { tuned: 0, listing: None, open: None }
    }

    pub fn radio_is_on(&mut self, station: u32) {
        self.tuned = station;
    }

    /// A script has asked for the count, as it does before it lists the stations.
    pub fn counted(&mut self, now: Instant, keys: Vec<u32>) {
        self.listing = Some(Listing { since: now, keys, last: None });
    }

    /// The key for one of the tiles, or none for a script that does not list them.
    pub fn key(&mut self, now: Instant, slot: usize) -> Option<u32> {
        let listing = self.listing.take().filter(|listing| listing.expects(now, slot))?;
        if slot == 0 {
            let selected = listing.keys.iter().position(|key| *key == self.tuned).unwrap_or(0);
            self.open = Some((Window::around(selected, listing.keys.len())?, listing.keys.clone()));
        }
        let (window, keys) = self.open.as_ref()?;
        let key = keys[window.station(slot)];
        let complete = slot + 1 == SLOTS && listing.last == Some(slot);
        self.listing = (!complete).then_some(Listing { last: Some(slot), ..listing });
        Some(key)
    }

    /// Follows the selection. Tiles with the first station of a pair are to show the second one.
    pub fn turn_to(&mut self, station: u32) -> Vec<(u32, u32)> {
        let Some((window, keys)) = &mut self.open else { return Vec::new() };
        let Some(index) = keys.iter().position(|key| *key == station) else { return Vec::new() };
        window.turn_to(index).iter().map(|change| (keys[change.from], keys[change.to])).collect()
    }
}

impl Listing {
    /// Scripts ask for each key once or twice before the next one.
    fn expects(&self, now: Instant, slot: usize) -> bool {
        let next = self.last.map_or(0..=0, |last| last..=last + 1);
        slot < SLOTS && next.contains(&slot) && now.duration_since(self.since) < LISTING
    }
}

/// A station's key, name and picture, the way the game hands them to the wheel's script.
pub type Look = [u8; 16];

/// The key of one of the interface's pictures.
type Picture = [u8; WORD];

/// The objects that the script keeps for each tile. Each starts with its type, which is a place in
/// a script's module. There is its own one, the one the page shows, the state of the page's tile,
/// which has the picture once more, and one that points to the last two.
const OWN: u64 = 0x32_fc18;
const SHOWN: u64 = 0x3b_4560;
const STATE: u64 = 0xb8_bd40;
const HOLDER: u64 = 0x38_5300;
/// The script's own has the station's key once more before the look.
const KEY: usize = 8;
const PICTURE_OF_LOOK: usize = 8;
const SHOWN_OF_HOLDER: usize = 0x10;
const STATE_OF_HOLDER: usize = 0x18;
const PICTURE_OF_STATE: u64 = 0x10;
const WORD: usize = 8;
/// Modules start at multiples of this, wherever they are loaded.
const MODULE_ALIGNMENT: u64 = 0x1_0000;

#[derive(Debug, PartialEq, Eq)]
pub struct Write {
    pub place: u64,
    pub bytes: Vec<u8>,
}

/// What to write into the scripts' memory so that the tiles with the first look of a pair get the
/// second one.
#[derive(Default)]
pub struct Repaint {
    pub writes: Vec<Write>,
    /// The objects the page shows that change, with their new pictures.
    shown: Vec<(u64, Picture)>,
    /// Which object the page shows for which state.
    holders: Vec<(u64, u64)>,
}

impl Repaint {
    /// Looks through a part of the memory, which begins at `start`.
    pub fn look_through(&mut self, start: u64, memory: &[u8], changes: &[(Look, Look)]) {
        const BLOCK: usize = 16;
        let words = memory.as_chunks::<WORD>().0;
        let (blocks, tail) = words.as_chunks::<BLOCK>();
        let mut scanned = 0;
        for (index, block) in blocks.iter().enumerate() {
            let mut hit = false;
            for word in block {
                let tag = u16::from_le_bytes([word[0], word[1]]);
                hit |= (tag == HOLDER as u16) | (tag == SHOWN as u16) | (tag == OWN as u16);
            }
            if hit {
                // The look starts one or two words after its type, possibly in the next block.
                let first = (index * BLOCK).max(scanned);
                scanned = ((index + 1) * BLOCK + 2).min(words.len());
                self.scan(start, memory, changes, first..scanned);
            }
        }
        self.scan(start, memory, changes, (words.len() - tail.len()).max(scanned)..words.len());
    }

    fn scan(
        &mut self,
        start: u64,
        memory: &[u8],
        changes: &[(Look, Look)],
        indices: std::ops::Range<usize>,
    ) {
        let words = memory.as_chunks::<WORD>().0;
        for index in indices {
            let word = &words[index];
            let place = index * WORD;
            if is_type(*word, HOLDER) {
                let pointer = |at| word_at(memory, place + at).map(u64::from_le_bytes);
                self.holders.extend(pointer(SHOWN_OF_HOLDER).zip(pointer(STATE_OF_HOLDER)));
                continue;
            }
            let Some((from, to)) = changes.iter().find(|(from, _)| from[..WORD] == word[..]) else {
                continue;
            };
            if memory.get(place..place + from.len()) != Some(from) {
                continue;
            }
            let has_type = |before: usize, offset| {
                let object = place.checked_sub(before).and_then(|object| word_at(memory, object));
                object.is_some_and(|word| is_type(word, offset))
            };
            if has_type(WORD, SHOWN) {
                let picture = word_at(to, PICTURE_OF_LOOK).expect("a look has a picture");
                self.shown.push((start + (place - WORD) as u64, picture));
                self.writes.push(Write { place: start + place as u64, bytes: to.to_vec() });
            } else if has_type(WORD + KEY, OWN) {
                let bytes = [&to[..4], &[0; 4], to].concat();
                self.writes.push(Write { place: start + (place - KEY) as u64, bytes });
            }
        }
    }

    /// The pictures in the states of the tiles that change. The page only looks at them again when
    /// it is told to, which the script leaves out while the radio is off.
    pub fn pictures(&self, read: impl Fn(u64) -> Option<[u8; WORD]>) -> Vec<Write> {
        let picture_of = |object| self.shown.iter().find(|(shown, _)| *shown == object);
        let changed = self.holders.iter().filter_map(|(shown, state)| {
            let (_, picture) = picture_of(*shown)?;
            read(*state).filter(|word| is_type(*word, STATE))?;
            Some(Write { place: state + PICTURE_OF_STATE, bytes: picture.to_vec() })
        });
        changed.collect()
    }
}

fn word_at(memory: &[u8], place: usize) -> Option<[u8; WORD]> {
    memory.get(place..)?.first_chunk().copied()
}

fn is_type(word: [u8; WORD], offset: u64) -> bool {
    let module = u64::from_le_bytes(word).checked_sub(offset);
    module.is_some_and(|module| module != 0 && module % MODULE_ALIGNMENT == 0)
}

#[cfg(test)]
mod tests;
