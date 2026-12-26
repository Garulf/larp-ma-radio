// SPDX-License-Identifier: GPL-3.0-or-later
//! The radios outside cars: the player's headphones and the portable radios around.

use crate::live_game::RadioLock;
use larp_ma_radio::scene::{PORTABLE_EARSHOT, Position};
use larp_ma_radio::signatures::{RADIO_IS_ON, RADIO_STATION_OF, RADIO_VOLUME_OF};
use vicehook::{Entity, Vector3, sys};

const OBJECTS: i32 = 2;
const MOST_OBJECTS: usize = 2048;
const LOOKS_PER_SEARCH: u32 = 10;

type StationOf = unsafe extern "system" fn(*mut u32, *const [u64; 2]) -> *mut u32;
type VolumeOf = unsafe extern "system" fn(*const [u64; 2]) -> f32;
type IsOn = unsafe extern "system" fn(*const [u64; 2], u8) -> u8;

/// A radio that is on.
#[derive(Clone, Copy)]
pub struct Radio {
    pub key: u32,
    pub volume: f32,
}

/// The radio of a person or object. `base` is where the game that `LiveGame` checked is loaded.
pub fn radio_of(base: u64, entity: Entity) -> Option<Radio> {
    const AUDIBLE_ONLY: u8 = 0;
    let handle = [entity.a, entity.b];
    let _lock = RadioLock::enter(base);
    // SAFETY: `LiveGame::attach` checked the code of all three, which take any handle and which the
    // game's scripts call under this lock too.
    unsafe {
        let station_of: StationOf = std::mem::transmute(base + RADIO_STATION_OF);
        let volume_of: VolumeOf = std::mem::transmute(base + RADIO_VOLUME_OF);
        let is_on: IsOn = std::mem::transmute(base + RADIO_IS_ON);
        let mut key = 0;
        station_of(&mut key, &handle);
        let on = key != 0 && is_on(&handle, AUDIBLE_ONLY) != 0;
        on.then(|| Radio { key, volume: volume_of(&handle) })
    }
}

/// The key of the station that a radio is on, or 0.
pub fn station_of(base: u64, handle: &[u64; 2]) -> u32 {
    let _lock = RadioLock::enter(base);
    let mut key = 0;
    // SAFETY: as in `radio_of`.
    unsafe {
        let station_of: StationOf = std::mem::transmute(base + RADIO_STATION_OF);
        station_of(&mut key, handle);
    }
    key
}

/// Finds portable radios by asking every object near the player, though not at every look.
#[derive(Default)]
pub struct NearbyRadios {
    looks: u32,
    known: Vec<Entity>,
}

impl NearbyRadios {
    /// The objects near the player whose radio is on, nearest first.
    pub fn look(&mut self, base: u64, player: Position) -> Vec<(Entity, Radio)> {
        let playing = |object: &Entity| Some((*object, radio_of(base, *object)?));
        if !self.looks.is_multiple_of(LOOKS_PER_SEARCH) {
            self.looks += 1;
            return self.known.iter().filter_map(playing).collect();
        }
        self.looks = 1;
        let found: Vec<_> = objects_near(player).iter().filter_map(playing).collect();
        self.known = found.iter().map(|(object, _)| *object).collect();
        found
    }
}

fn objects_near([x, y, z]: Position) -> Vec<Entity> {
    let mut near = vec![Entity::default(); MOST_OBJECTS];
    let place = Vector3::new(x, y, z);
    // SAFETY: only called on the script's own fiber, and the buffer's length is passed with it.
    let count = unsafe {
        sys::worldGetNear(OBJECTS, &place, PORTABLE_EARSHOT, near.as_mut_ptr(), MOST_OBJECTS as i32)
    };
    near.truncate(usize::try_from(count).unwrap_or(0));
    near
}
