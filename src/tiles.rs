// SPDX-License-Identifier: GPL-3.0-or-later
//! The radio wheel's own list of station names and pictures, build 1.0.2.1. ViceHook's `radio.cpp`
//! describes it: 24 bytes a tile, holding the station, its name's label and its picture.

use crate::registry::Game;

const LIST: u64 = 0x08;
const SIZES: u64 = 0x10;
const TILE_SIZE: usize = 24;
const MOST_TILES: u16 = 512;
/// The game may still be reading a list it was given, so none is freed. This bounds them.
const MAX_LISTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    /// The station's key, which is also the label its name is looked up by.
    pub station: u32,
    pub picture: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Unreadable,
    UnexpectedSize { count: u16, room: u16 },
    NoMemory,
    WriteFailed,
    ReplacedTooOften,
}

/// Puts tiles on the wheel's list.
#[derive(Default)]
pub struct Wheel {
    lists_made: usize,
}

impl Wheel {
    /// Adds the tiles that are missing and says whether there were any. Call it with the game's
    /// radio lock held.
    pub fn ensure(&mut self, game: &mut dyn Game, wanted: &[Tile]) -> Result<bool, Refusal> {
        let Some(manager) = game.manager() else { return Ok(false) };
        let list = u64::from_le_bytes(read(game, manager + LIST)?);
        let (count, room) = sizes(read(game, manager + SIZES)?);
        if list == 0 || count == 0 {
            return Ok(false);
        }
        if count > room || room > MOST_TILES {
            return Err(Refusal::UnexpectedSize { count, room });
        }
        let mut tiles = vec![0; usize::from(count) * TILE_SIZE];
        if !game.read(list, &mut tiles) {
            return Err(Refusal::Unreadable);
        }
        let shown: Vec<[u8; TILE_SIZE]> = tiles.as_chunks().0.to_vec();
        let missing: Vec<_> =
            wanted.iter().map(|tile| tile.entry()).filter(|tile| !shown.contains(tile)).collect();
        if missing.is_empty() {
            return Ok(false);
        }
        if self.lists_made == MAX_LISTS {
            return Err(Refusal::ReplacedTooOften);
        }
        tiles.extend(missing.iter().flatten());
        let longer = game.allocate(tiles.len()).ok_or(Refusal::NoMemory)?;
        self.lists_made += 1;
        let count = (count + missing.len() as u16).to_le_bytes();
        let written = game.write(longer, &tiles)
            && game.write(manager + LIST, &longer.to_le_bytes())
            && game.write(manager + SIZES, &[count, count].concat());
        written.then_some(true).ok_or(Refusal::WriteFailed)
    }
}

impl Tile {
    fn entry(self) -> [u8; TILE_SIZE] {
        let mut bytes = [0; TILE_SIZE];
        bytes[..4].copy_from_slice(&self.station.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.station.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.picture.to_le_bytes());
        bytes
    }
}

fn sizes([a, b, c, d]: [u8; 4]) -> (u16, u16) {
    (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
}

fn read<const N: usize>(game: &dyn Game, address: u64) -> Result<[u8; N], Refusal> {
    let mut bytes = [0; N];
    game.read(address, &mut bytes).then_some(bytes).ok_or(Refusal::Unreadable)
}

#[cfg(test)]
mod tests;
