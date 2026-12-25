// SPDX-License-Identifier: GPL-3.0-or-later
//! Lists the calls to some of the game's functions in the order they are made.

use crate::{log, radios};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Instant;
use vicehook::sys;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

const SECONDS: u32 = 5;
const MOST: usize = 400_000;
const MOST_LISTED: usize = 1500;
const LONGEST: usize = 60;

type Function = unsafe extern "system" fn(u64, u64, u64, u64) -> u64;

struct Call {
    function: usize,
    at: Instant,
    took_us: u32,
    thread: u32,
    arguments: [u64; 4],
    result: u64,
}

static CALLS: Mutex<Option<Vec<Call>>> = Mutex::new(None);
static ORIGINALS: [AtomicPtr<c_void>; 8] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 8];
/// Methods of the script, and what to look for in its memory before and after each.
static SOUGHT: Mutex<(Vec<u64>, u64)> = Mutex::new((Vec::new(), 0));
type Places = Vec<u64>;
static SEEN: Mutex<Vec<(u64, Places, Places)>> = Mutex::new(Vec::new());
static PLACES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

unsafe extern "system" fn called<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let seeking = SOUGHT.try_lock().ok().and_then(|sought| {
        let (ref methods, text) = *sought;
        methods.contains(&b).then_some(text)
    });
    let before = seeking.map(in_script_heap);
    let at = Instant::now();
    // SAFETY: ViceHook set it to call the game's code as it was, with the game's own arguments.
    let result = unsafe {
        let original = ORIGINALS[N].load(Ordering::Acquire);
        std::mem::transmute::<*mut c_void, Function>(original)(a, b, c, d)
    };
    let took_us = at.elapsed().as_micros() as u32;
    if let (Some(text), Some(before), Ok(mut seen)) = (seeking, before, SEEN.try_lock())
        && seen.len() < 60
    {
        seen.push((b, before, in_script_heap(text)));
    }
    if let Ok(mut calls) = CALLS.try_lock()
        && let Some(calls) = calls.as_mut()
        && calls.len() < MOST
    {
        // SAFETY: a plain query.
        let thread = unsafe { GetCurrentThreadId() };
        calls.push(Call { function: N, at, took_us, thread, arguments: [a, b, c, d], result });
    }
    result
}

/// Where the script's garbage collected memory begins, and its size.
const SCRIPT_HEAP: u64 = 0xabc_e1e8;
const SCRIPT_HEAP_SIZE: usize = 0x100_0000;

fn in_script_heap(what: u64) -> Vec<u64> {
    // SAFETY: a plain query of ViceHook, and it checks the ranges it reads.
    unsafe {
        let mut heap = 0u64;
        let place = sys::getGameBase().byte_add(SCRIPT_HEAP as usize);
        sys::memRead(place, (&raw mut heap).cast(), 8);
        let mut bytes = vec![0u8; SCRIPT_HEAP_SIZE];
        for (index, piece) in bytes.chunks_mut(0x1_0000).enumerate() {
            let from = (heap + index as u64 * 0x1_0000) as *const c_void;
            sys::memRead(from, piece.as_mut_ptr().cast(), piece.len());
        }
        let what = what.to_le_bytes();
        let found = memchr::memmem::find_iter(&bytes, &what);
        found.map(|offset| heap + offset as u64).collect()
    }
}

/// `request` is what to look for in the script's memory, and then its methods, in hexadecimal.
pub fn seek_around(request: &str) {
    let mut numbers =
        request.split_whitespace().filter_map(|text| u64::from_str_radix(text, 16).ok());
    let what = numbers.next().unwrap_or(0);
    SEEN.lock().unwrap().clear();
    *SOUGHT.lock().unwrap() = (numbers.collect(), what);
    let start = Instant::now();
    let now = in_script_heap(what);
    log(&format!("now at {now:x?}, looked for {:?}", start.elapsed()));
    vicehook::wait(SECONDS * 1000);
    SOUGHT.lock().unwrap().0.clear();
    for (method, before, after) in SEEN.lock().unwrap().iter() {
        log(&format!("method {method:x}: {before:x?} then {after:x?}"));
    }
    log("sought");
}

/// `request` holds up to eight places in the game. Functions once listed stay so until a reload.
/// Of very many calls, only the first with each second argument is listed.
/// `near <value>` at the end lists all calls around those that have the value as an argument.
pub fn list(request: &str) {
    let (request, near) = match request.split_once("near") {
        Some((places, value)) => (places, u64::from_str_radix(value.trim(), 16).ok()),
        None => (request, None),
    };
    for place in request.split_whitespace().filter_map(|text| usize::from_str_radix(text, 16).ok())
    {
        let mut places = PLACES.lock().unwrap();
        if !places.contains(&place) {
            if places.len() == ORIGINALS.len() || !hook(place, places.len()) {
                log(&format!("{place:x} can't be hooked"));
                continue;
            }
            places.push(place);
        }
    }
    *CALLS.lock().unwrap() = Some(Vec::with_capacity(MOST));
    let start = Instant::now();
    vicehook::wait(SECONDS * 1000);
    let mut calls = CALLS.lock().unwrap().take().unwrap_or_default();
    let places = PLACES.lock().unwrap();
    let count = calls.len();
    if let Some(near) = near {
        keep_near(near, &mut calls);
    }
    let mut times: BTreeMap<(usize, u64), u32> = BTreeMap::new();
    calls
        .iter()
        .for_each(|call| *times.entry((call.function, call.arguments[1])).or_default() += 1);
    let mut listed = BTreeSet::new();
    for Call { function, at, took_us, thread, arguments: [a, b, c, d], result } in &calls {
        if calls.len() > MOST_LISTED && !listed.insert((*function, *b)) {
            continue;
        }
        let times = times[&(*function, *b)];
        let (ms, place) = (at.duration_since(start).as_secs_f32() * 1000.0, places[*function]);
        log(&format!(
            "call {ms:.2} thread {thread} {place:x}: {a:x} {b:x} {c:x} {d:x} -> {result:x} x{times} {took_us} us"
        ));
    }
    calls.sort_by_key(|call| std::cmp::Reverse(call.took_us));
    calls.truncate(LONGEST);
    calls.sort_by_key(|call| call.at);
    for Call { at, took_us, thread, arguments, .. } in &calls {
        let ms = at.duration_since(start).as_secs_f32() * 1000.0;
        log(&format!("long {ms:.2} thread {thread}: {arguments:x?} {took_us} us"));
    }
    log(&format!("listed {count} calls"));
}

fn keep_near(value: u64, calls: &mut Vec<Call>) {
    const BEFORE: usize = 10;
    const AFTER: usize = 60;
    let has_value = |call: &Call| call.arguments.contains(&value);
    let Some(thread) = calls.iter().find(|call| has_value(call)).map(|call| call.thread) else {
        return calls.clear();
    };
    calls.retain(|call| call.thread == thread);
    calls.sort_by_key(|call| call.at);
    let first = calls.iter().position(has_value).unwrap_or(0);
    let last = calls.iter().rposition(has_value).unwrap_or(0);
    calls.truncate(last + AFTER);
    calls.drain(..first.saturating_sub(BEFORE));
}

fn hook(place: usize, slot: usize) -> bool {
    let detours: [Function; 8] = [
        called::<0>,
        called::<1>,
        called::<2>,
        called::<3>,
        called::<4>,
        called::<5>,
        called::<6>,
        called::<7>,
    ];
    // SAFETY: the place is a function of the only game build this runs on, and the detour hands on
    // the four register arguments.
    unsafe {
        let target = sys::getGameBase().byte_add(place);
        let start = *target.cast::<[u8; 16]>();
        sys::hookInstall(
            radios::own_module().cast(),
            target,
            detours[slot] as *mut c_void,
            ORIGINALS[slot].as_ptr(),
            start.as_ptr().cast(),
            start.len() as i32,
        ) != 0
    }
}
