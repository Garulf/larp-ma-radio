// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::taps::{Tapped, Taps};

const SLOT: u64 = 0x5555;
const STREAM: usize = 0x800;
const FIRST: usize = 0x1000;
const SECOND: usize = 0x1400;

fn put(memory: &mut [u8], address: usize, value: u64) {
    memory[address..address + 8].copy_from_slice(&value.to_le_bytes());
}

fn station(memory: &mut [u8], address: usize, tracks: &[usize]) {
    put(memory, address + 0x14, tracks.len() as u64);
    put(memory, address + 0x18, address as u64 + 0x40);
    for (n, track) in tracks.iter().enumerate() {
        put(memory, address + 0x40 + n * 8, *track as u64);
    }
}

fn reader(memory: &[u8]) -> impl Fn(u64, &mut [u8]) -> bool {
    |address, out| {
        let at = address as usize;
        let Some(data) = memory.get(at..at + out.len()) else { return false };
        out.copy_from_slice(data);
        true
    }
}

#[test]
fn eighteen_stations_and_podcasts_read_one_list_and_one_page_each() {
    let mut memory = vec![0; 20 * PAGE];
    let stations: Vec<_> = (1..=19).map(|n| n * PAGE as u64).collect();
    for address in &stations {
        let at = *address as usize;
        station(&mut memory, at, &[at + 0x100, at + 0x500, at + 0x900]);
    }
    let mut reads = 0;
    let tracks = Tracks::collect(&stations[..18], Some(stations[18]), |a, out| {
        reads += 1;
        reader(&memory)(a, out)
    });
    assert_eq!(reads, 38);
    put(&mut memory, FIRST + 0x100 + 0x318, STREAM as u64);
    let mut reads = 0;
    let read = |a, out: &mut [u8]| {
        reads += 1;
        reader(&memory)(a, out)
    };
    assert_eq!(tracks.station(SLOT, read, || unreachable!()), None);
    assert_eq!(reads, 20);
}

#[test]
fn a_reused_decoder_follows_the_live_slot_and_episode_on_every_piece() {
    let mut memory = vec![0; 3 * PAGE];
    station(&mut memory, 0x100, &[FIRST]);
    station(&mut memory, 0x200, &[SECOND]);
    let tracks = Tracks::collect(&[0x100], Some(0x200), reader(&memory));
    let taps = Taps::new();
    let submit = |memory: &[u8], ours| {
        match tracks.station(SLOT, reader(memory), || ours) {
            Some(station) => taps.assign(1, station),
            None => taps.release(1),
        }
        taps.find(1)
    };
    put(&mut memory, STREAM + 0x48, SLOT);
    put(&mut memory, FIRST + 0x318, STREAM as u64);
    assert_eq!(submit(&memory, false), Some(Tapped::Station(0)));
    put(&mut memory, STREAM + 0x48, SLOT + 1);
    assert_eq!(submit(&memory, false), None);
    put(&mut memory, STREAM + 0x48, SLOT);
    put(&mut memory, FIRST + 0x318, 0);
    put(&mut memory, SECOND + 0x318, STREAM as u64);
    assert_eq!(submit(&memory, true), Some(Tapped::Station(1)));
    assert_eq!(submit(&memory, false), None);
    station(&mut memory, 0x100, &[SECOND]);
    let rebuilt = Tracks::collect(&[0x100], None, reader(&memory));
    assert_eq!(rebuilt.station(SLOT, reader(&memory), || false), Some(0));
}

#[test]
fn failed_batches_retry_individual_pointers_in_station_order() {
    let mut memory = vec![0; 3 * PAGE];
    station(&mut memory, 0x100, &[SECOND, FIRST]);
    station(&mut memory, 0x200, &[0x2000]);
    put(&mut memory, FIRST + 0x318, STREAM as u64);
    put(&mut memory, STREAM + 0x48, SLOT);
    let limited = |a, out: &mut [u8]| out.len() <= 12 && a != 0x1718 && reader(&memory)(a, out);
    let tracks = Tracks::collect(&[0x100, 0x200], None, limited);
    assert_eq!(tracks.station(SLOT, limited, || false), Some(0));
}

#[test]
fn separate_pages_are_read_separately_and_the_first_station_wins() {
    let mut memory = vec![0; 4 * PAGE];
    station(&mut memory, 0x100, &[0x2000]);
    station(&mut memory, 0x200, &[FIRST]);
    put(&mut memory, 0x2318, STREAM as u64);
    put(&mut memory, FIRST + 0x318, STREAM as u64);
    put(&mut memory, STREAM + 0x48, SLOT);
    let tracks = Tracks::collect(&[0x100, 0x200], None, reader(&memory));
    let mut reads = 0;
    let read = |a, out: &mut [u8]| {
        reads += 1;
        assert_eq!(out.len(), 8);
        reader(&memory)(a, out)
    };
    assert_eq!(tracks.station(SLOT, read, || unreachable!()), Some(0));
    assert_eq!(reads, 2);
}
