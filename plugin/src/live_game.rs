// SPDX-License-Identifier: GPL-3.0-or-later
//! The running game, seen from a ViceHook script.

use crate::radios::{NearbyRadios, radio_of};
use larp_ma_radio::approach::{Browsing, GamePace, nearby};
use larp_ma_radio::registry::Game;
use larp_ma_radio::scene::{CarRadio, Portable, Scene};
use larp_ma_radio::signatures::*;
use std::ffi::c_void;
use std::time::Instant;
use vicehook::natives::{AUDIO, ENTITY, MISC, PED, PLAYER};
use vicehook::{Arg, Entity, sys};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const STATION_SIZE: usize = 0x660;
const RECEIVER_STATION: u64 = 0x1c0;
const RECEIVER_ENABLED: u64 = 0x3d7;
const STATION_DESCRIPTOR: u64 = 0x360;
const DESCRIPTOR_KEY: u64 = 8;

const IS_PED_SITTING_IN_ANY_VEHICLE: u64 = 0x1246_0107_7D95_5A79;
const DOES_PLAYER_VEH_HAVE_RADIO: u64 = 0x0045_375E_EF69_681D;
const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const IS_RADIO_RETUNING: u64 = 0xB5DE_B19A_5EAE_58C6;
const IS_ANY_CONVERSATION_PLAYING: u64 = 0x0FE6_A190_5D35_3621;
const IS_CINEMATIC_CAM_RENDERING: u64 = 0xCE55_2407_4083_87F8;

type LockRoutine = unsafe extern "system" fn(*mut c_void);
type Allocate = unsafe extern "system" fn(usize) -> *mut c_void;
type Construct = unsafe extern "system" fn(*mut c_void, *const [u8; 80]) -> *mut c_void;
type Initialize = unsafe extern "system" fn(*mut c_void);
type EntityFromHandle = unsafe extern "system" fn(*const [u64; 2]) -> u64;
type ReceiverOfEntity = unsafe extern "system" fn(u64) -> u64;
type CanPlay = unsafe extern "system" fn(u64) -> u8;
type CameraFrame = unsafe extern "system" fn(*mut Camera);

/// The camera's right, forward and up directions and its position, four numbers each.
#[repr(C, align(16))]
#[derive(Default)]
struct Camera([[f32; 4]; 4]);

pub struct LiveGame {
    base: u64,
    last_car: Option<Entity>,
    around: NearbyRadios,
    browsing: Browsing,
    pace: GamePace,
    /// Everything that is on one of our stations now, with that station.
    on_air: Vec<(Entity, usize)>,
}

impl LiveGame {
    pub fn attach() -> Result<Self, String> {
        // SAFETY: both are plain queries of ViceHook.
        let (version, base) = unsafe { (sys::getGameVersion(), sys::getGameBase() as u64) };
        if version != GAME_VERSION {
            return Err(format!("game version {version} is not supported"));
        }
        match first_mismatch(read_memory, base) {
            Some(name) => Err(format!("game code differs: {name}")),
            None => Ok(Self {
                base,
                last_car: None,
                around: NearbyRadios::default(),
                browsing: Browsing::default(),
                pace: GamePace::default(),
                on_air: Vec::new(),
            }),
        }
    }

    pub fn lock_radio(&self) -> RadioLock {
        RadioLock::enter(self.base)
    }

    /// The tuned station's index and its name hash.
    pub fn tuned_station(&self) -> (i32, u32) {
        let index = AUDIO::GET_PLAYER_RADIO_STATION_INDEX();
        (index, AUDIO::GET_RADIO_STATION_NAME(index) as u32)
    }

    pub fn unlocked_count(&self) -> i32 {
        AUDIO::GET_NUM_UNLOCKED_RADIO_STATIONS()
    }

    /// The player, cars and objects whose radio is on a station of ours.
    pub fn listening_to(&self, station: usize) -> Vec<Entity> {
        let tuned = self.on_air.iter().filter(|(_, on)| *on == station);
        tuned.map(|(entity, _)| *entity).collect()
    }

    pub fn settings(&self) -> Settings {
        Settings { base: self.base }
    }

    /// What the car radio code needs to know. `station_of` finds our station from its key. `ours` is
    /// how many are on the wheel, where they are the last.
    pub fn look(
        &mut self,
        station_of: impl Fn(u32) -> Option<usize>,
        ours: usize,
    ) -> Option<Scene> {
        let ped = PLAYER::PLAYER_PED_ID();
        if ped == Entity::default() {
            return None;
        }
        let seated = flag(IS_PED_SITTING_IN_ANY_VEHICLE, &[&ped]);
        if seated {
            let car = PED::GET_VEHICLE_PED_IS_USING(ped, false);
            self.last_car = flag(DOES_PLAYER_VEH_HAVE_RADIO, &[]).then_some(car);
        }
        self.last_car = self.last_car.filter(|car| flag(DOES_ENTITY_EXIST, &[car]));
        let car = self.last_car.map(|car| {
            let (key, powered) = self.receiver(car).unwrap_or_default();
            CarRadio { station: station_of(key), powered, position: place_of(car) }
        });
        let headphones = radio_of(self.base, ped).and_then(|radio| station_of(radio.key));
        let player = place_of(ped);
        let mut around = self.around.look(self.base, player);
        around.retain(|(_, radio)| station_of(radio.key).is_some());
        let portable = around.first().and_then(|(object, radio)| {
            let station = station_of(radio.key)?;
            Some(Portable { station, volume: radio.volume, position: place_of(*object) })
        });
        let car_station = car.filter(|car| car.powered).and_then(|car| car.station);
        self.on_air = Vec::from_iter(self.last_car.zip(car_station));
        self.on_air.extend(headphones.map(|station| (ped, station)));
        self.on_air.extend(
            around.iter().filter_map(|(object, radio)| Some((*object, station_of(radio.key)?))),
        );
        let camera = self.camera();
        let (selected, tuned) = self.tuned_station();
        let selected = selected as usize;
        let now = Instant::now();
        let wheel_open = self.pace.is_slowed(now, MISC::GET_GAME_TIMER());
        let browsing = self.browsing.step(now, selected, wheel_open);
        let ring = self.unlocked_count() as usize;
        Some(Scene {
            seated,
            retuning: flag(IS_RADIO_RETUNING, &[]),
            tuned: station_of(tuned),
            car,
            headphones,
            portable,
            player,
            camera: xyz(camera.0[3]),
            camera_right: xyz(camera.0[0]),
            speech: flag(IS_ANY_CONVERSATION_PLAYING, &[&false]),
            cinematic: flag(IS_CINEMATIC_CAM_RENDERING, &[]),
            nearby: if browsing { nearby(selected, ring, ours) } else { Default::default() },
        })
    }

    /// The key of the station a car's radio is on, and whether that radio can be heard.
    fn receiver(&self, car: Entity) -> Option<(u32, bool)> {
        let _lock = self.lock_radio();
        // SAFETY: `attach` checked the code of all three queries, which the game itself makes
        // under this lock, and `car` exists.
        unsafe {
            let entity_from_handle: EntityFromHandle =
                std::mem::transmute(self.base + ENTITY_FROM_HANDLE);
            let receiver_of_entity: ReceiverOfEntity =
                std::mem::transmute(self.base + RECEIVER_OF_ENTITY);
            let can_play: CanPlay = std::mem::transmute(self.base + CAR_RADIO_CAN_PLAY);
            let entity = Some(entity_from_handle(&[car.a, car.b])).filter(|entity| *entity != 0)?;
            let receiver = Some(receiver_of_entity(entity)).filter(|receiver| *receiver != 0)?;
            let station = read_pointer(receiver + RECEIVER_STATION)?;
            let descriptor = read_pointer(station + STATION_DESCRIPTOR)?;
            let key = u32::from_le_bytes(read_array(descriptor + DESCRIPTOR_KEY)?);
            let [enabled] = read_array(receiver + RECEIVER_ENABLED)?;
            Some((key, enabled == 1 && can_play(entity) != 0))
        }
    }

    fn camera(&self) -> Camera {
        let _lock = self.lock_radio();
        let mut camera = Camera::default();
        // SAFETY: `attach` checked the code, which fills in 64 aligned bytes.
        unsafe {
            let frame: CameraFrame = std::mem::transmute(self.base + CAMERA_FRAME);
            frame(&mut camera);
        }
        camera
    }
}

/// A yes or no answer from the game, which only sets the lowest byte.
fn flag(native: u64, arguments: &[&dyn Arg]) -> bool {
    // SAFETY: only called on the script's own fiber, with the arguments the native takes.
    unsafe { vicehook::invoke::<u32>(native, arguments) & 0xff != 0 }
}

fn place_of(entity: Entity) -> [f32; 3] {
    let place = ENTITY::GET_ENTITY_COORDS(entity, true);
    [place.x, place.y, place.z]
}

fn xyz([x, y, z, _]: [f32; 4]) -> [f32; 3] {
    [x, y, z]
}

/// The parts of the game's state that any thread may read, also while scripts stand still.
#[derive(Clone, Copy)]
pub struct Settings {
    base: u64,
}

impl Settings {
    /// The radio volume from 0 to 1, or none while the game or the map is paused.
    pub fn radio_volume(&self) -> Option<f32> {
        if self.paused()? {
            return None;
        }
        let radio = u32::from_le_bytes(read_array(self.base + RADIO_VOLUME)?);
        let master = u32::from_le_bytes(read_array(self.base + MASTER_VOLUME)?);
        (radio <= 10 && master <= 10).then_some(radio as f32 * master as f32 * 0.01)
    }

    fn paused(&self) -> Option<bool> {
        const PAUSE_AND_MAP: [u32; 2] = [0x01c4_6ad2, 0x8646_b488];
        const OPEN: u8 = 2;
        let manager = read_pointer(self.base + APP_MANAGER_POINTER)?;
        let table = read_pointer(manager + 0x20)?;
        let count = u16::from_le_bytes(read_array(manager + 0x28)?);
        if !(1..=1024).contains(&count) {
            return None;
        }
        let mut entries = vec![0; usize::from(count) * 16];
        if !read_memory(table, &mut entries) {
            return None;
        }
        for entry in entries.as_chunks::<16>().0 {
            let (key, app) = entry.split_at(8);
            if !PAUSE_AND_MAP.map(u32::to_le_bytes).contains(key[..4].try_into().ok()?) {
                continue;
            }
            let app = u64::from_le_bytes(app.try_into().ok()?);
            let getter = read_pointer(read_pointer(app)? + 0x28)?;
            if getter != self.base + APP_STATE_GETTER {
                return None;
            }
            let [state] = read_array(app + 0x3a)?;
            if state >= OPEN {
                return Some(true);
            }
        }
        Some(false)
    }
}

pub struct RadioLock {
    leave: LockRoutine,
    object: *mut c_void,
}

impl RadioLock {
    /// `base` is where the game that `LiveGame` checked is loaded.
    pub fn enter(base: u64) -> Self {
        let object = (base + LOCK_OBJECT) as *mut c_void;
        // SAFETY: `LiveGame::attach` checked the code at both addresses, and this is the game's
        // radio lock.
        unsafe {
            let enter: LockRoutine = std::mem::transmute(base + LOCK_ENTER);
            let leave: LockRoutine = std::mem::transmute(base + LOCK_LEAVE);
            enter(object);
            Self { leave, object }
        }
    }
}

impl Drop for RadioLock {
    fn drop(&mut self) {
        // SAFETY: `enter` entered this lock on this thread.
        unsafe { (self.leave)(self.object) }
    }
}

impl Game for LiveGame {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        read_memory(address, out)
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> bool {
        let mut done = 0;
        // SAFETY: the kernel checks the target range; `bytes` is valid for its length.
        let ok = unsafe {
            WriteProcessMemory(
                GetCurrentProcess(),
                address as *const c_void,
                bytes.as_ptr().cast(),
                bytes.len(),
                &mut done,
            )
        };
        ok != 0 && done == bytes.len()
    }

    fn allocate(&mut self, size: usize) -> Option<u64> {
        // SAFETY: `attach` checked the code, which takes a size and gives none or that much memory.
        let memory = unsafe {
            let allocate: Allocate = std::mem::transmute(self.base + STATION_ALLOCATE);
            allocate(size)
        };
        (!memory.is_null()).then_some(memory as u64)
    }

    fn manager(&self) -> Option<u64> {
        read_pointer(self.base + MANAGER_POINTER)
    }

    fn tuned_index(&mut self) -> Option<u32> {
        u32::try_from(AUDIO::GET_PLAYER_RADIO_STATION_INDEX()).ok()
    }

    fn build_station(&mut self, descriptor: [u8; 80]) -> Option<u64> {
        let station = self.allocate(STATION_SIZE)?;
        let descriptor: &'static [u8; 80] = Box::leak(Box::new(descriptor));
        // SAFETY: `attach` checked the code of both functions, and `station` is as large as the game
        // makes one. The game keeps the descriptor's address, so it lives until the process ends.
        unsafe {
            let construct: Construct = std::mem::transmute(self.base + STATION_CONSTRUCT);
            let initialize: Initialize = std::mem::transmute(self.base + STATION_INITIALIZE);
            construct(station as *mut c_void, descriptor);
            initialize(station as *mut c_void);
        }
        Some(station)
    }
}

fn read_array<const N: usize>(address: u64) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    read_memory(address, &mut bytes).then_some(bytes)
}

fn read_pointer(address: u64) -> Option<u64> {
    read_array(address).map(u64::from_le_bytes).filter(|pointer| *pointer != 0)
}

pub fn read_memory(address: u64, out: &mut [u8]) -> bool {
    let mut done = 0;
    // SAFETY: the kernel checks the source range; `out` is valid for its length.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut done,
        )
    };
    ok != 0 && done == out.len()
}
