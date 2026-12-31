// SPDX-License-Identifier: GPL-3.0-or-later
//! A station's tracks survive between table checks. Their streams can change on every packet.

const TRACK_COUNT: u64 = 0x14;
const MOST_TRACKS: usize = 8;
const STREAM_OF_TRACK: u64 = 0x318;
const SLOT_OF_STREAM: u64 = 0x48;
const PAGE: usize = 4096;

struct Track {
    stream: u64,
    station: usize,
}

struct Batch {
    address: u64,
    bytes: usize,
    count: usize,
}

pub struct Tracks {
    tracks: Vec<Track>,
    batches: Vec<Batch>,
    shared: usize,
}

impl Tracks {
    pub const fn empty() -> Self {
        Self { tracks: Vec::new(), batches: Vec::new(), shared: 0 }
    }

    pub fn collect(
        ours: &[u64],
        podcasts: Option<u64>,
        mut read: impl FnMut(u64, &mut [u8]) -> bool,
    ) -> Self {
        let mut tracks = Vec::new();
        for (station, address) in ours.iter().copied().chain(podcasts).enumerate() {
            let mut header = [0; 12];
            if !read(address + TRACK_COUNT, &mut header) {
                continue;
            }
            let (count, list) = header.split_first_chunk::<4>().unwrap();
            let count = (u32::from_le_bytes(*count) as usize).min(MOST_TRACKS);
            let list = u64::from_le_bytes(list.try_into().unwrap());
            if count == 0 || list == 0 {
                continue;
            }
            let mut pointers = [[0; 8]; MOST_TRACKS];
            let pointers = &mut pointers[..count];
            if !read(list, pointers.as_flattened_mut()) {
                for (i, entry) in pointers.iter_mut().enumerate() {
                    if !read(list + i as u64 * 8, entry) {
                        *entry = [0; 8];
                    }
                }
            }
            for pointer in pointers {
                let track = u64::from_le_bytes(*pointer);
                if track != 0 {
                    tracks.push(Track { stream: track + STREAM_OF_TRACK, station });
                }
            }
        }
        let same_page = |a: &Track, b: &Track| {
            a.stream.is_multiple_of(8)
                && b.stream.is_multiple_of(8)
                && a.stream / PAGE as u64 == b.stream / PAGE as u64
        };
        let batches = tracks
            .chunk_by(same_page)
            .map(|group| {
                let address = group.iter().map(|track| track.stream).min().unwrap();
                let last = group.iter().map(|track| track.stream).max().unwrap();
                Batch { address, bytes: (last - address) as usize + 8, count: group.len() }
            })
            .collect();
        Self { tracks, batches, shared: ours.len() }
    }

    pub fn station(
        &self,
        slot: u64,
        mut read: impl FnMut(u64, &mut [u8]) -> bool,
        our_episode: impl FnOnce() -> bool,
    ) -> Option<usize> {
        let mut bytes = [0; PAGE];
        let mut remaining = self.tracks.as_slice();
        for batch in &self.batches {
            let (group, rest) = remaining.split_at(batch.count);
            remaining = rest;
            let valid = read(batch.address, &mut bytes[..batch.bytes]);
            for track in group {
                let stream = if valid {
                    let at = (track.stream - batch.address) as usize;
                    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
                } else if batch.count > 1 {
                    pointer(&mut read, track.stream)
                } else {
                    continue;
                };
                if stream != 0 && pointer(&mut read, stream + SLOT_OF_STREAM) == slot {
                    return (track.station != self.shared || our_episode())
                        .then_some(track.station);
                }
            }
        }
        None
    }
}

fn pointer(read: &mut impl FnMut(u64, &mut [u8]) -> bool, address: u64) -> u64 {
    let mut bytes = [0; 8];
    if read(address, &mut bytes) { u64::from_le_bytes(bytes) } else { 0 }
}

#[cfg(test)]
mod tests;
