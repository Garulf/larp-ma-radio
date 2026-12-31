// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;

const MANAGER: u64 = 0x1000_0000;
const TABLE: u64 = MANAGER + 0x40;
const TOTAL: u64 = MANAGER + 0x840;
const UNLOCKED: u64 = MANAGER + 0x964;
const WKTT: u32 = 0x8aa1_5692;
const TEMPLATE: u32 = 0xc774_fde1;
const TEMPLATE_SLOT: usize = 60;
const CARRIER: u32 = 0x2d31_ab60;
const CARRIER_SLOT: usize = 13;
const FIRST: NewStation = NewStation { key: 0x4d41_5231 };
const SECOND: NewStation = NewStation { key: 0x4d41_5232 };

struct FakeGame {
    regions: BTreeMap<u64, Vec<u8>>,
    tuned: u32,
    built: Vec<Descriptor>,
    reads: Cell<usize>,
    writes: usize,
    failing_write: Option<usize>,
}

fn stock_station(slot: usize) -> u64 {
    0x2000_0000 + slot as u64 * 0x1000
}

fn descriptor(key: u32, flags: u32, order: u32, tracks: u32) -> Descriptor {
    let mut d = [0u8; size_of::<Descriptor>()];
    d[0] = 0x10;
    d[1..5].copy_from_slice(&flags.to_le_bytes());
    d[8..12].copy_from_slice(&key.to_le_bytes());
    d[12..16].copy_from_slice(&order.to_le_bytes());
    d[0x3c..0x40].copy_from_slice(&tracks.to_le_bytes());
    d
}

impl FakeGame {
    fn new(unlocked: usize) -> Self {
        let mut game = Self {
            regions: BTreeMap::from([(MANAGER, vec![0; 0x1000])]),
            tuned: NO_STATION,
            built: Vec::new(),
            reads: Cell::new(0),
            writes: 0,
            failing_write: None,
        };
        for slot in 0..STOCK_COUNT {
            let order = (slot as u32 + 2) * 1000;
            let d = match slot {
                20 => descriptor(WKTT, 0x101, 22000, 9),
                TEMPLATE_SLOT => descriptor(TEMPLATE, 0x111, order, 0),
                CARRIER_SLOT => descriptor(CARRIER, 0x101, order, 1),
                s if s < unlocked => descriptor(1000 + s as u32, 0x101, order, 9),
                s => descriptor(1000 + s as u32, 0x105, order, 9),
            };
            game.place_station(stock_station(slot), d);
        }
        game.load_stock_table(unlocked);
        game
    }

    fn place_station(&mut self, station: u64, d: Descriptor) {
        let data = station + 0x800;
        let mut body = vec![0; 0x660];
        body[0x360..0x368].copy_from_slice(&data.to_le_bytes());
        self.regions.insert(station, body);
        self.regions.insert(data, d.to_vec());
    }

    fn load_stock_table(&mut self, unlocked: usize) {
        self.regions.insert(MANAGER, vec![0; 0x1000]);
        for slot in 0..STOCK_COUNT {
            self.poke(TABLE + slot as u64 * 8, &stock_station(slot).to_le_bytes());
        }
        self.poke(TOTAL, &(STOCK_COUNT as u32).to_le_bytes());
        self.poke(UNLOCKED, &(unlocked as u32).to_le_bytes());
    }

    fn poke(&mut self, address: u64, bytes: &[u8]) {
        let (start, region) = self.regions.range_mut(..=address).next_back().unwrap();
        let at = (address - start) as usize;
        region[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn u32(&self, address: u64) -> u32 {
        let mut b = [0; 4];
        assert!(self.read(address, &mut b));
        u32::from_le_bytes(b)
    }

    fn slot(&self, slot: usize) -> u64 {
        let mut b = [0; 8];
        assert!(self.read(TABLE + slot as u64 * 8, &mut b));
        u64::from_le_bytes(b)
    }

    fn key(&self, slot: usize) -> u32 {
        let mut data = [0; 8];
        assert!(self.read(self.slot(slot) + 0x360, &mut data));
        self.u32(u64::from_le_bytes(data) + 8)
    }

    fn slots_with(&self, wanted: NewStation) -> Vec<usize> {
        let total = self.u32(TOTAL) as usize;
        (0..total).filter(|s| self.key(*s) == wanted.key).collect()
    }
}

impl Game for FakeGame {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        self.reads.set(self.reads.get() + 1);
        let Some((start, region)) = self.regions.range(..=address).next_back() else {
            return false;
        };
        let at = (address - start) as usize;
        let Some(bytes) = region.get(at..at + out.len()) else {
            return false;
        };
        out.copy_from_slice(bytes);
        true
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> bool {
        self.writes += 1;
        if self.failing_write == Some(self.writes) {
            return false;
        }
        self.poke(address, bytes);
        true
    }

    fn allocate(&mut self, _: usize) -> Option<u64> {
        None
    }

    fn manager(&self) -> Option<u64> {
        Some(MANAGER)
    }

    fn tuned_index(&mut self) -> Option<u32> {
        Some(self.tuned)
    }

    fn build_station(&mut self, d: Descriptor) -> Option<u64> {
        let station = 0x5000_0000 + self.built.len() as u64 * 0x1000;
        self.built.push(d);
        self.place_station(station, d);
        Some(station)
    }
}

fn assert_refused_untouched(mut game: FakeGame, expected: Refusal) {
    let before = game.regions[&MANAGER].clone();
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!(result, Err(expected));
    assert_eq!(game.writes, 0);
    assert_eq!(game.regions[&MANAGER], before);
}

#[test]
fn one_station_is_inserted_after_the_unlocked_ones() {
    let mut game = FakeGame::new(22);
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!(result, Ok(Outcome::Added));
    assert_eq!((game.u32(TOTAL), game.u32(UNLOCKED)), (142, 23));
    assert_eq!(game.key(22), FIRST.key);
    for slot in 0..22 {
        assert_eq!(game.slot(slot), stock_station(slot));
    }
    for slot in 22..STOCK_COUNT {
        assert_eq!(game.slot(slot + 1), stock_station(slot));
    }
}

#[test]
fn two_stations_keep_the_order_given() {
    let mut game = FakeGame::new(22);
    let result = Registry::default().ensure(&mut game, &[FIRST, SECOND]);
    assert_eq!(result, Ok(Outcome::Added));
    assert_eq!((game.u32(TOTAL), game.u32(UNLOCKED)), (143, 24));
    assert_eq!((game.key(22), game.key(23)), (FIRST.key, SECOND.key));
    assert_eq!(game.slot(24), stock_station(22));
}

#[test]
fn insertion_follows_every_unlocked_station() {
    let mut game = FakeGame::new(24);
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!(result, Ok(Outcome::Added));
    assert_eq!(game.slots_with(FIRST), [24]);
    assert_eq!(game.slot(23), stock_station(23));
}

#[test]
fn new_stations_are_broadcasts_with_the_carriers_music() {
    let mut game = FakeGame::new(22);
    let highest_unlocked_order = 23_000;
    let (list, others) = ([7; 12], [9; 16]);
    let template = stock_station(TEMPLATE_SLOT) + 0x800;
    game.poke(template + 0x10, &(-2.0f32).to_le_bytes());
    game.poke(template + 0x40, &others);
    game.poke(stock_station(CARRIER_SLOT) + 0x840, &list);
    Registry::default().ensure(&mut game, &[FIRST, SECOND]).unwrap();
    let expected = |station: NewStation, order: u32| {
        let mut d = descriptor(station.key, 0x101, highest_unlocked_order + order, 1);
        d[0x40..0x4c].copy_from_slice(&list);
        d[0x4c..0x5c].copy_from_slice(&others);
        d
    };
    assert_eq!(game.built, [expected(FIRST, 1000), expected(SECOND, 2000)]);
}

#[test]
fn stations_are_found_by_their_key() {
    let mut game = FakeGame::new(22);
    let mut registry = Registry::default();
    registry.ensure(&mut game, &[FIRST, SECOND]).unwrap();
    assert_eq!(find(&game, SECOND.key), Some(registry.stations()[1]));
    assert_eq!(find(&game, CARRIER), Some(stock_station(CARRIER_SLOT)));
    assert_eq!(find(&game, 1), None);
}

#[test]
fn calling_again_changes_nothing() {
    let mut game = FakeGame::new(22);
    let mut registry = Registry::default();
    registry.ensure(&mut game, &[FIRST, SECOND]).unwrap();
    let writes = game.writes;
    game.tuned = 22;
    let again = registry.ensure(&mut game, &[FIRST, SECOND]);
    assert_eq!(again, Ok(Outcome::AlreadyPresent));
    assert_eq!((game.writes, game.built.len()), (writes, 2));
}

#[test]
fn rebuilt_table_gets_the_same_stations_again() {
    let mut game = FakeGame::new(22);
    let mut registry = Registry::default();
    registry.ensure(&mut game, &[FIRST, SECOND]).unwrap();
    game.load_stock_table(23);
    let again = registry.ensure(&mut game, &[FIRST, SECOND]);
    assert_eq!(again, Ok(Outcome::Added));
    assert_eq!(game.slots_with(FIRST), [23]);
    assert_eq!(game.slots_with(SECOND), [24]);
}

#[test]
fn many_stations_outlast_many_loaded_saves() {
    let many: Vec<_> = (1..=32).map(|key| NewStation { key }).collect();
    let mut game = FakeGame::new(22);
    let mut registry = Registry::default();
    for _ in 0..60 {
        game.load_stock_table(22);
        assert_eq!(registry.ensure(&mut game, &many), Ok(Outcome::Added));
    }
    let refused = (0..1000).find_map(|_| {
        game.load_stock_table(22);
        registry.ensure(&mut game, &many).err()
    });
    assert_eq!(refused, Some(Refusal::EngineFailed("too many stations")));
}

#[test]
fn without_stations_the_table_is_left_alone() {
    let mut game = FakeGame::new(22);
    let result = Registry::default().ensure(&mut game, &[]);
    assert_eq!((result, game.writes), (Ok(Outcome::AlreadyPresent), 0));
}

#[test]
fn empty_table_is_not_ready() {
    let mut game = FakeGame::new(22);
    game.poke(TOTAL, &0u32.to_le_bytes());
    game.poke(UNLOCKED, &0u32.to_le_bytes());
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!((result, game.writes), (Ok(Outcome::NotReady), 0));
}

#[test]
fn hidden_receiver_in_use_waits() {
    let mut game = FakeGame::new(22);
    game.tuned = 30;
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!((result, game.writes), (Ok(Outcome::NotReady), 0));
}

#[test]
fn an_original_station_playing_does_not_hold_up_insertion() {
    let mut game = FakeGame::new(22);
    game.tuned = 21;
    let result = Registry::default().ensure(&mut game, &[FIRST]);
    assert_eq!(result, Ok(Outcome::Added));
}

#[test]
fn unexpected_total_is_refused() {
    let mut game = FakeGame::new(22);
    game.poke(TOTAL, &142u32.to_le_bytes());
    assert_refused_untouched(game, Refusal::UnexpectedTotal(142));
}

#[test]
fn missing_wktt_is_refused() {
    let mut game = FakeGame::new(22);
    game.place_station(stock_station(20), descriptor(7, 0x101, 22000, 9));
    assert_refused_untouched(game, Refusal::UnexpectedStation("WKTT"));
}

#[test]
fn missing_template_is_refused() {
    let mut game = FakeGame::new(22);
    game.place_station(stock_station(TEMPLATE_SLOT), descriptor(7, 0x111, 62000, 0));
    assert_refused_untouched(game, Refusal::NoTemplate);
}

#[test]
fn missing_carrier_is_refused() {
    let mut game = FakeGame::new(22);
    game.place_station(stock_station(CARRIER_SLOT), descriptor(CARRIER, 0x101, 15000, 2));
    assert_refused_untouched(game, Refusal::NoCarrier);
}

#[test]
fn unreadable_station_is_refused() {
    let mut game = FakeGame::new(22);
    game.poke(TABLE + 8 * 100, &0u64.to_le_bytes());
    assert_refused_untouched(game, Refusal::Unreadable("station"));
}

#[test]
fn failed_write_restores_the_table() {
    for failing in 1..=3 {
        let mut game = FakeGame::new(22);
        game.failing_write = Some(failing);
        let before = game.regions[&MANAGER].clone();
        let result = Registry::default().ensure(&mut game, &[FIRST, SECOND]);
        assert_eq!(result, Err(Refusal::WriteFailed { restored: true }));
        assert_eq!(game.regions[&MANAGER], before, "write {failing}");
    }
}

#[test]
fn a_station_hint_must_still_be_in_the_table_and_have_the_same_key() {
    let mut game = FakeGame::new(22);
    let old = find(&game, CARRIER);
    assert_eq!(game.reads.replace(0), 3 + 2 * (CARRIER_SLOT + 1));
    assert_eq!(find_again(&game, CARRIER, old), old);
    assert_eq!(game.reads.replace(0), 3 + 2);

    let replacement = stock_station(STOCK_COUNT);
    game.place_station(replacement, descriptor(CARRIER, 0x101, 1000, 1));
    game.poke(TABLE + CARRIER_SLOT as u64 * 8, &replacement.to_le_bytes());
    assert_eq!(find_again(&game, CARRIER, old), Some(replacement));

    game.load_stock_table(22);
    game.place_station(stock_station(CARRIER_SLOT), descriptor(123, 0x101, 1000, 1));
    game.place_station(stock_station(5), descriptor(CARRIER, 0x101, 1000, 1));
    assert_eq!(find_again(&game, CARRIER, old), Some(stock_station(5)));
    game.poke(TOTAL, &0u32.to_le_bytes());
    assert_eq!(find_again(&game, CARRIER, old), None);
}
