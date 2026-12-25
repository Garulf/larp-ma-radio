// SPDX-License-Identifier: GPL-3.0-or-later
//! Lists who and what near the player has a radio, and what the game's scripts ask about radios.

use crate::log;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};
use vicehook::natives::{ENTITY, OBJECT, PLAYER};
use vicehook::{Entity, Vector3, model_key, sys};

const LOCK_OBJECT: u64 = 0xaad_44e0;
const LOCK_ENTER: u64 = 0x4b40;
const LOCK_LEAVE: u64 = 0x4d9_dab0;
const STATION_OF: u64 = 0x4c0_8790;
const VOLUME_OF: u64 = 0x4c0_8830;
const IS_ON: u64 = 0x58c_bd30;
const REQUEST_STATION: u64 = 0x4c0_e3f0;
const ENTITY_FROM_HANDLE: u64 = 0x35_0170;
const RECEIVER_OF_ENTITY: u64 = 0x1be_5130;
const LINK_OF_ENTITY: u64 = 0x197_7810;

const OBJECTS: i32 = 2;
const MOST_OBJECTS: usize = 4096;

type Handle = [u64; 2];
type Lock = unsafe extern "system" fn(*mut c_void);
type StationOf = unsafe extern "system" fn(*mut u32, *const Handle) -> *mut u32;
type VolumeOf = unsafe extern "system" fn(*const Handle) -> f32;
type IsOn = unsafe extern "system" fn(*const Handle, u8) -> u8;
type RequestStation = unsafe extern "system" fn(*const Handle, u32, u8, u8) -> u8;
type EntityFromHandle = unsafe extern "system" fn(*const Handle) -> u64;
type ReceiverOf = unsafe extern "system" fn(u64) -> u64;
type LinkOf = unsafe extern "system" fn(u64, *mut Id) -> u8;

#[repr(C, align(16))]
#[derive(Default)]
struct Id([u64; 2]);

static SPAWNED: Mutex<Option<Handle>> = Mutex::new(None);
static ASKED: Mutex<Vec<(&str, Handle)>> = Mutex::new(Vec::new());
static GAME_STATION_OF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

fn at<F: Copy>(place: u64) -> F {
    // SAFETY: a plain query of ViceHook, and every use names the type of the code at that place.
    unsafe { std::mem::transmute_copy(&(sys::getGameBase() as u64 + place)) }
}

fn describe(handle: Handle) -> Option<String> {
    // SAFETY: the game asks these same questions under this lock.
    unsafe {
        at::<Lock>(LOCK_ENTER)(at::<*mut c_void>(LOCK_OBJECT));
        let entity = at::<EntityFromHandle>(ENTITY_FROM_HANDLE)(&handle);
        let mut id = Id::default();
        let found = (entity != 0).then(|| {
            let linked = at::<LinkOf>(LINK_OF_ENTITY)(entity, &mut id) != 0;
            let receiver = at::<ReceiverOf>(RECEIVER_OF_ENTITY)(entity);
            (linked || receiver != 0).then(|| {
                let mut station = 0;
                at::<StationOf>(STATION_OF)(&mut station, &handle);
                let volume = at::<VolumeOf>(VOLUME_OF)(&handle);
                let raw = at::<IsOn>(IS_ON)(&handle, 1);
                let on = at::<IsOn>(IS_ON)(&handle, 0);
                format!(
                    "station {station:08x} volume {volume} on {on} raw {raw} linked {linked} \
                     receiver {receiver:#x}"
                )
            })
        });
        at::<Lock>(LOCK_LEAVE)(at::<*mut c_void>(LOCK_OBJECT));
        found.flatten()
    }
}

/// Everything near the player that has a radio, nearest first.
fn radios_near(metres: f32) -> Vec<Entity> {
    let start = std::time::Instant::now();
    let here = ENTITY::GET_ENTITY_COORDS(PLAYER::PLAYER_PED_ID(), true);
    let mut near = vec![Entity::default(); MOST_OBJECTS];
    // SAFETY: the buffer's length is passed with it.
    let count = unsafe {
        sys::worldGetNear(OBJECTS, &here, metres, near.as_mut_ptr(), MOST_OBJECTS as i32)
    };
    near.truncate(count.max(0) as usize);
    let objects = near.len();
    near.retain(|object| describe([object.a, object.b]).is_some());
    log(&format!("asked {objects} objects in {:?}", start.elapsed()));
    near
}

pub fn log_radios(metres: f32) {
    let player = PLAYER::PLAYER_PED_ID();
    let here = ENTITY::GET_ENTITY_COORDS(player, true);
    let own = describe([player.a, player.b]).unwrap_or_else(|| "no radio".to_owned());
    log(&format!("player: {own}"));
    for object in radios_near(metres) {
        let radio = describe([object.a, object.b]).unwrap_or_default();
        let place = ENTITY::GET_ENTITY_COORDS(object, true);
        let away = ((place.x - here.x).powi(2) + (place.y - here.y).powi(2)).sqrt();
        let model = ENTITY::GET_ENTITY_MODEL(object);
        let handle = object.b;
        log(&format!("object {handle:x} model {model:x} at {away:.1} m: {radio}"));
    }
}

/// Asks for a station, by its key, on the nearest radio or on the player's own.
pub fn request(key: &str, own: bool) {
    let Ok(key) = u32::from_str_radix(key, 16) else { return log("not a key") };
    let target =
        if own { Some(PLAYER::PLAYER_PED_ID()) } else { radios_near(30.0).first().copied() };
    let Some(target) = target else { return log("no radio near") };
    let handle = [target.a, target.b];
    // SAFETY: the game asks this under the same lock.
    let taken = unsafe {
        at::<Lock>(LOCK_ENTER)(at::<*mut c_void>(LOCK_OBJECT));
        let taken = at::<RequestStation>(REQUEST_STATION)(&handle, key, 0, 0);
        at::<Lock>(LOCK_LEAVE)(at::<*mut c_void>(LOCK_OBJECT));
        taken
    };
    log(&format!("station {key:08x} asked of {:x}: taken {taken}", handle[1]));
}

pub fn spawn(model: &str) {
    let player = PLAYER::PLAYER_PED_ID();
    let ahead = Vector3::new(0.0, 1.5, 0.0);
    let place = ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(player, ahead);
    let mut object = Entity::default();
    // SAFETY: called on the script's fiber, and `object` outlives the call.
    let made = unsafe { sys::spawnObject(model_key(model), place, &mut object) } != 0;
    let handle = object.b;
    log(&format!("{model}: made {made}, {handle:x}"));
    if made {
        *SPAWNED.lock().unwrap() = Some([object.a, object.b]);
        let grounded = OBJECT::PLACE_OBJECT_ON_GROUND_PROPERLY(object, true, false);
        let heading = ENTITY::GET_ENTITY_HEADING(player) + std::f32::consts::PI;
        ENTITY::SET_ENTITY_HEADING(object, heading);
        log(&format!("on the ground: {grounded}"));
        let radio = describe([object.a, object.b]);
        log(&format!("{model}: {}", radio.as_deref().unwrap_or("no radio")));
    }
}

/// Puts the last object that `spawn` made so far ahead of the player, who stays where they are.
pub fn set_ahead(metres: f32) {
    let Some([a, b]) = *SPAWNED.lock().unwrap() else { return log("nothing was spawned") };
    let ahead = Vector3::new(0.0, metres, 0.0);
    let player = PLAYER::PLAYER_PED_ID();
    let place = ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(player, ahead);
    let object = Entity { a, b };
    ENTITY::SET_ENTITY_COORDS(object, place, false, false, false, false, 0.0);
    OBJECT::PLACE_OBJECT_ON_GROUND_PROPERLY(object, true, false);
    log(&format!("the radio is {metres} m ahead"));
}

/// Stands the player so far from the last object that `spawn` made, on the side they are on, and
/// facing it.
pub fn stand_off(metres: f32) {
    let Some([a, b]) = *SPAWNED.lock().unwrap() else { return log("nothing was spawned") };
    let player = PLAYER::PLAYER_PED_ID();
    let radio = ENTITY::GET_ENTITY_COORDS(Entity { a, b }, true);
    let here = ENTITY::GET_ENTITY_COORDS(player, true);
    let (x, y) = (here.x - radio.x, here.y - radio.y);
    let now = x.hypot(y).max(0.01);
    let place = Vector3::new(radio.x + x / now * metres, radio.y + y / now * metres, here.z - 0.9);
    ENTITY::SET_ENTITY_COORDS(player, place, false, false, false, false, 0.0);
    ENTITY::SET_ENTITY_HEADING(player, x.atan2(-y));
    log(&format!("{metres} m from the radio"));
}

unsafe extern "system" fn asked_station(out: *mut u32, handle: *const Handle) -> *mut u32 {
    // SAFETY: the arguments are the game's own, and ViceHook set the original.
    unsafe {
        if let Some(handle) = handle.as_ref()
            && let Ok(mut asked) = ASKED.lock()
            && !asked.contains(&("station", *handle))
            && asked.len() < 200
        {
            asked.push(("station", *handle));
        }
        let original = GAME_STATION_OF.load(Ordering::Acquire);
        std::mem::transmute::<*mut c_void, StationOf>(original)(out, handle)
    }
}

/// Notes from now on which things the game's scripts ask the station of.
pub fn listen() {
    const START: [u8; 16] = [
        0x56, 0x57, 0x48, 0x83, 0xec, 0x58, 0x48, 0x89, 0xce, 0x48, 0x8b, 0x02, 0x48, 0x8b, 0x4a, 8,
    ];
    // SAFETY: the code's start is checked, and the detour takes what the game's function takes.
    let hooked = unsafe {
        sys::hookInstall(
            own_module().cast(),
            at(STATION_OF),
            asked_station as *mut c_void,
            GAME_STATION_OF.as_ptr(),
            START.as_ptr().cast(),
            START.len() as i32,
        )
    };
    log(&format!("listening: {}", hooked != 0));
}

pub fn log_asked() {
    let asked = std::mem::take(&mut *ASKED.lock().unwrap());
    log(&format!("the game asked about {} things", asked.len()));
    for (what, handle) in asked {
        let radio = describe(handle).unwrap_or_else(|| "no radio".to_owned());
        let place = ENTITY::GET_ENTITY_TYPE(Entity { a: handle[0], b: handle[1] });
        log(&format!("asked {what} of {:x} {:x}, kind {place}: {radio}", handle[0], handle[1]));
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut *mut c_void) -> i32;
}

pub fn own_module() -> *mut c_void {
    const FROM_ADDRESS_AND_KEEP: u32 = 0x4 | 0x1;
    let mut module = std::ptr::null_mut();
    // SAFETY: the address is inside this module.
    unsafe { GetModuleHandleExW(FROM_ADDRESS_AND_KEEP, (&raw const ASKED).cast(), &mut module) };
    module
}
