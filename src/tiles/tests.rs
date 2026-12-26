// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::registry::Descriptor;
use std::collections::BTreeMap;

const MANAGER: u64 = 0x1000;
const STOCK_LIST: u64 = 0x10_0000;
const HEAP: u64 = 0x20_0000;
const OURS: [Tile; 2] =
    [Tile { station: 0x4d41_5231, picture: 7 }, Tile { station: 0x4d41_5232, picture: 8 }];

struct FakeGame {
    regions: BTreeMap<u64, Vec<u8>>,
    allocations: u64,
    out_of_memory: bool,
    writes_left: usize,
}

impl FakeGame {
    fn new(count: u16, room: u16) -> Self {
        let mut game = Self {
            regions: BTreeMap::from([(MANAGER, vec![0; 0x20])]),
            allocations: 0,
            out_of_memory: false,
            writes_left: usize::MAX,
        };
        game.load_stock_list(count, room);
        game
    }

    fn load_stock_list(&mut self, count: u16, room: u16) {
        let tiles = (0..u32::from(room)).flat_map(|n| entry(100 + n, u64::from(n))).collect();
        self.regions.insert(STOCK_LIST, tiles);
        let manager = self.regions.get_mut(&MANAGER).unwrap();
        manager[8..16].copy_from_slice(&STOCK_LIST.to_le_bytes());
        manager[16..18].copy_from_slice(&count.to_le_bytes());
        manager[18..20].copy_from_slice(&room.to_le_bytes());
    }

    fn header(&self) -> (u64, u16, u16) {
        let manager = &self.regions[&MANAGER];
        (
            u64::from_le_bytes(manager[8..16].try_into().unwrap()),
            u16::from_le_bytes(manager[16..18].try_into().unwrap()),
            u16::from_le_bytes(manager[18..20].try_into().unwrap()),
        )
    }

    fn tiles(&self) -> Vec<(u32, u32, u64)> {
        let (list, count, _) = self.header();
        let bytes = &self.regions[&list][..usize::from(count) * 24];
        bytes
            .as_chunks::<24>()
            .0
            .iter()
            .map(|tile| {
                (
                    u32::from_le_bytes(tile[..4].try_into().unwrap()),
                    u32::from_le_bytes(tile[4..8].try_into().unwrap()),
                    u64::from_le_bytes(tile[8..16].try_into().unwrap()),
                )
            })
            .collect()
    }
}

fn entry(station: u32, picture: u64) -> [u8; 24] {
    let mut bytes = [0; 24];
    bytes[..4].copy_from_slice(&station.to_le_bytes());
    bytes[4..8].copy_from_slice(&station.to_le_bytes());
    bytes[8..16].copy_from_slice(&picture.to_le_bytes());
    bytes
}

impl Game for FakeGame {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let Some((start, region)) = self.regions.range(..=address).next_back() else {
            return false;
        };
        let at = (address - start) as usize;
        let Some(bytes) = region.get(at..at + out.len()) else { return false };
        out.copy_from_slice(bytes);
        true
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> bool {
        if self.writes_left == 0 {
            return false;
        }
        self.writes_left -= 1;
        let (start, region) = self.regions.range_mut(..=address).next_back().unwrap();
        let at = (address - start) as usize;
        region[at..at + bytes.len()].copy_from_slice(bytes);
        true
    }

    fn allocate(&mut self, size: usize) -> Option<u64> {
        if self.out_of_memory {
            return None;
        }
        let address = HEAP + self.allocations * 0x1_0000;
        self.allocations += 1;
        self.regions.insert(address, vec![0xcc; size]);
        Some(address)
    }

    fn manager(&self) -> Option<u64> {
        Some(MANAGER)
    }

    fn tuned_index(&mut self) -> Option<u32> {
        None
    }

    fn build_station(&mut self, _: Descriptor) -> Option<u64> {
        None
    }
}

#[test]
fn tiles_go_after_the_games_own_in_a_longer_list() {
    let mut game = FakeGame::new(24, 24);
    let before = game.tiles();
    assert_eq!(Wheel::default().ensure(&mut game, &OURS), Ok(true));
    let after = game.tiles();
    assert_eq!(after[..24], before);
    assert_eq!(
        after[24..],
        [(OURS[0].station, OURS[0].station, 7), (OURS[1].station, OURS[1].station, 8)]
    );
    let (list, count, room) = game.header();
    assert_ne!(list, STOCK_LIST);
    assert!(room >= count);
}

#[test]
fn tiles_already_there_are_left_alone() {
    let mut game = FakeGame::new(24, 24);
    let mut wheel = Wheel::default();
    assert_eq!(wheel.ensure(&mut game, &OURS), Ok(true));
    let header = game.header();
    assert_eq!(wheel.ensure(&mut game, &OURS), Ok(false));
    assert_eq!((game.header(), game.allocations), (header, 1));
}

#[test]
fn tiles_come_back_when_the_game_makes_its_list_again() {
    let mut game = FakeGame::new(24, 24);
    let mut wheel = Wheel::default();
    assert_eq!(wheel.ensure(&mut game, &OURS), Ok(true));
    game.load_stock_list(24, 24);
    assert_eq!(wheel.ensure(&mut game, &OURS), Ok(true));
    assert_eq!(game.tiles().len(), 26);
}

#[test]
fn a_list_that_is_not_made_yet_is_waited_for() {
    let mut game = FakeGame::new(0, 0);
    assert_eq!(Wheel::default().ensure(&mut game, &OURS), Ok(false));
    assert_eq!(game.allocations, 0);
}

#[test]
fn no_wanted_tiles_change_nothing() {
    let mut game = FakeGame::new(24, 24);
    assert_eq!(Wheel::default().ensure(&mut game, &[]), Ok(false));
    assert_eq!(game.header(), (STOCK_LIST, 24, 24));
}

#[test]
fn an_impossible_list_is_refused() {
    let mut game = FakeGame::new(24, 24);
    game.regions.get_mut(&MANAGER).unwrap()[18..20].copy_from_slice(&3u16.to_le_bytes());
    let refusal = Refusal::UnexpectedSize { count: 24, room: 3 };
    assert_eq!(Wheel::default().ensure(&mut game, &OURS), Err(refusal));
}

#[test]
fn without_memory_the_list_stays_as_it_was() {
    let mut game = FakeGame::new(24, 24);
    game.out_of_memory = true;
    assert_eq!(Wheel::default().ensure(&mut game, &OURS), Err(Refusal::NoMemory));
    assert_eq!(game.header(), (STOCK_LIST, 24, 24));
}

/// The list may be read between any two writes, so a failure must never leave it half changed.
#[test]
fn a_failed_write_leaves_a_list_the_game_can_read() {
    for writes in 0..3 {
        let mut game = FakeGame::new(24, 24);
        let before = game.tiles();
        game.writes_left = writes;
        assert_eq!(
            Wheel::default().ensure(&mut game, &OURS),
            Err(Refusal::WriteFailed),
            "{writes}"
        );
        assert_eq!(game.tiles(), before, "{writes}");
        let (_, count, room) = game.header();
        assert!(room >= count);
    }
}

#[test]
fn a_game_that_keeps_dropping_the_tiles_is_given_up_on() {
    let mut game = FakeGame::new(24, 24);
    let mut wheel = Wheel::default();
    let refused = (0..1000).find_map(|_| {
        game.load_stock_list(24, 24);
        wheel.ensure(&mut game, &OURS).err()
    });
    assert_eq!(refused, Some(Refusal::ReplacedTooOften));
}
