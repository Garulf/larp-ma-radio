// SPDX-License-Identifier: GPL-3.0-or-later
//! Gives the wheel's script as many tiles as its page can show, and changes those out of sight
//! while the selection moves.

use crate::hook::Original;
use crate::live_game::{read_array, read_memory, read_pointer};
use crate::script_call::{Call, Native, ask};
use larp_ma_radio::signatures::*;
use larp_ma_radio::wheel_window::{Look, Repaint, SLOTS, Wheel, Write};
use std::ffi::c_void;
use std::ops::Range;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use vicehook::natives::AUDIO;
use vicehook::sys;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE, VirtualQuery,
};

static COUNT: Original = Original::new();
static KEY: Original = Original::new();
static TUNED: Original = Original::new();
static TUNING: Original = Original::new();
static READY: AtomicBool = AtomicBool::new(false);
static WHEEL: Mutex<Wheel> = Mutex::new(Wheel::new());

pub fn attach(module: HMODULE) -> bool {
    let hooks: [(&'static Original, Function, Native); 4] = [
        (&COUNT, STATION_COUNT, station_count),
        (&KEY, STATION_KEY, station_key),
        (&TUNED, TUNED_TO, tuned_to),
        (&TUNING, TUNE, tune),
    ];
    let hooks = hooks.map(|(original, game, ours)| (original, game, ours as *const c_void));
    let ready = [STATION_LOOK, FIELD_CHANGED]
        .iter()
        .all(|function| function.is_there(read_memory, game(0)))
        // SAFETY: scripts call all of these with a pointer to a `Call`.
        && unsafe { crate::hook::attach(module, hooks) };
    READY.store(ready, Ordering::Release);
    ready
}

/// How many stations there really are.
pub fn unlocked_count() -> i32 {
    match COUNT.get() {
        Some(_) => ask(&COUNT, &[]) as i32,
        None => AUDIO::GET_NUM_UNLOCKED_RADIO_STATIONS(),
    }
}

fn game(place: u64) -> u64 {
    // SAFETY: a plain query of ViceHook.
    unsafe { sys::getGameBase() as u64 + place }
}

unsafe extern "system" fn station_count(call: &Call) {
    call.hand_on(&COUNT);
    if !READY.load(Ordering::Acquire) {
        return;
    }
    let real = call.arguments::<0>().and_then(|_| call.answered());
    let Some(count) = real.filter(|count| *count as usize > SLOTS) else { return };
    let keys = (0..count).map(|index| ask(&KEY, &[index])).collect();
    WHEEL.lock().unwrap().counted(Instant::now(), keys);
    call.answer(SLOTS as u32);
}

unsafe extern "system" fn station_key(call: &Call) {
    let asked = call.arguments().map(|[index]| index as u32 as usize);
    match asked.and_then(|slot| WHEEL.lock().unwrap().key(Instant::now(), slot)) {
        Some(key) => call.answer(key),
        None => call.hand_on(&KEY),
    }
}

unsafe extern "system" fn tuned_to(call: &Call) {
    call.hand_on(&TUNED);
    if let Some(station) = call.arguments::<2>().and_then(|_| call.answered()) {
        WHEEL.lock().unwrap().radio_is_on(station);
    }
}

unsafe extern "system" fn tune(call: &Call) {
    call.hand_on(&TUNING);
    let Some([_, _, station]) = call.arguments() else { return };
    let changes = WHEEL.lock().unwrap().turn_to(station as u32);
    if !changes.is_empty() {
        let looks: Vec<_> =
            changes.iter().map(|(from, to)| (look_of(*from), look_of(*to))).collect();
        repaint_tiles(&looks);
    }
}

/// A script waits for the answer of `tune` meanwhile, so nothing moves in the scripts' memory.
fn repaint_tiles(looks: &[(Look, Look)]) {
    let Some(start) = read_pointer(game(ALL_OBJECTS)) else { return };
    let mut repaint = Repaint::default();
    for part in readable_parts(start..start + ALL_OBJECTS_SIZE) {
        // SAFETY: Windows says that all of it can be read, and nothing is written meanwhile.
        let memory = unsafe {
            std::slice::from_raw_parts(part.start as *const u8, (part.end - part.start) as usize)
        };
        repaint.look_through(part.start, memory, looks);
    }
    repaint.writes.iter().for_each(write);
    for picture in repaint.pictures(read_array) {
        write(&picture);
        call_game(FIELD_CHANGED, &[WHEEL_PAGE, picture.place]);
    }
}

fn write(Write { place, bytes }: &Write) {
    // SAFETY: the place is inside a tile's object, which was found there just now.
    unsafe { (*place as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
}

/// Calls one of the functions that `attach` checked, the way a script does.
fn call_game(function: Function, arguments: &[u64]) {
    let call = Call::new(arguments, &mut []);
    // SAFETY: scripts call all of these with a pointer to a `Call`.
    unsafe { std::mem::transmute::<u64, Native>(game(function.place))(&call) }
}

/// The scripts' memory has gaps.
fn readable_parts(whole: Range<u64>) -> Vec<Range<u64>> {
    const READABLE: u32 = PAGE_READONLY | PAGE_READWRITE;
    let mut parts: Vec<Range<u64>> = Vec::new();
    let mut place = whole.start;
    while place < whole.end {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        let size = size_of_val(&region);
        // SAFETY: a plain query, with the size of the answer.
        if unsafe { VirtualQuery(place as *const c_void, &mut region, size) } == 0 {
            break;
        }
        let end = (region.BaseAddress as u64 + region.RegionSize as u64).min(whole.end);
        if region.State == MEM_COMMIT && region.Protect & !READABLE == 0 {
            match parts.last_mut().filter(|part| part.end == place) {
                Some(part) => part.end = end,
                None => parts.push(place..end),
            }
        }
        place = end;
    }
    parts
}

fn look_of(station: u32) -> Look {
    let mut look = [0u8; 32];
    // The function fills in 24 bytes.
    call_game(STATION_LOOK, &[station.into(), look.as_mut_ptr() as u64]);
    look[..16].try_into().unwrap()
}
