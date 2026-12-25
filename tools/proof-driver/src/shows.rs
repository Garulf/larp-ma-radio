// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts one more show on the page of podcasts while the game's script lists its own.

use crate::{log, radios, read};
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::*};
use vicehook::sys;

/// Makes an object of a type and puts its address where the first argument says.
const NEW_OBJECT: usize = 0x7c_d470;
/// Finds the method of a type that a call in the script means.
const FIND_METHOD: usize = 0x53f_3510;

/// The script's module moves from start to start. Types are told by their place in it, and the
/// game passes this place in it along with each new object.
const PASSED_ALONG: u64 = 0x45_c698;
const SHOW: u64 = 0x31_a9b0;
const TILE_LIST: u64 = 0x30_d860;
const PAGE: u64 = 0x38_cd30;
const EPISODE_LIST: u64 = 0x31_7408;

type Function = unsafe extern "system" fn(u64, u64, u64, u64) -> u64;

static NEW_OBJECT_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static FIND_METHOD_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static EXTRA: AtomicU64 = AtomicU64::new(0);
static MODULE: AtomicU64 = AtomicU64::new(0);
static OPEN_PAGE: AtomicU64 = AtomicU64::new(0);
static SHOWS: AtomicU64 = AtomicU64::new(0);
static APPENDED: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn new_object(out: u64, kind: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the game's own call with its own arguments, and `out` is where it puts the object.
    let (result, object) = unsafe {
        let original = NEW_OBJECT_ORIGINAL.load(Acquire);
        let result = std::mem::transmute::<*mut c_void, Function>(original)(out, kind, c, d);
        (result, *(out as *const u64))
    };
    let module = c.wrapping_sub(PASSED_ALONG);
    match kind.wrapping_sub(module) {
        PAGE => {
            MODULE.store(module, Relaxed);
            OPEN_PAGE.store(object, Relaxed);
            SHOWS.store(0, Relaxed);
        }
        SHOW => _ = SHOWS.fetch_add(1, Relaxed),
        _ => {}
    }
    result
}

unsafe extern "system" fn find_method(kind: u64, b: u64, c: u64, d: u64) -> u64 {
    let own = kind.wrapping_sub(MODULE.load(Relaxed));
    if SHOWS.load(Relaxed) > 0 && ![PAGE, TILE_LIST, EPISODE_LIST].contains(&own) {
        append(OPEN_PAGE.load(Relaxed), SHOWS.swap(0, Relaxed));
    }
    // SAFETY: the game's own call with its own arguments.
    unsafe {
        let original = FIND_METHOD_ORIGINAL.load(Acquire);
        std::mem::transmute::<*mut c_void, Function>(original)(kind, b, c, d)
    }
}

fn append(page: u64, shows: u64) {
    let extra = EXTRA.load(Relaxed);
    let list = read::<24>(page).map(|bytes| {
        let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        (word(0), word(8), word(16) & 0xffff_ffff)
    });
    let page_type = MODULE.load(Relaxed) + PAGE;
    let Some((_, items, count)) = list.filter(|(kind, ..)| *kind == page_type) else {
        return APPENDED.store(1, Relaxed);
    };
    let room = read::<4>(items + 8).map_or(0, |bytes| u64::from(u32::from_le_bytes(bytes)));
    APPENDED.store(count << 32 | room << 16 | shows << 8 | 2, Relaxed);
    if extra == 0 || count != shows || count >= room {
        return;
    }
    // SAFETY: the list and its items were read just now, on the thread that is filling them.
    unsafe {
        *((items + 0x28 + 8 * count) as *mut u64) = extra;
        *((page + 0x10) as *mut u32) = count as u32 + 1;
    }
    APPENDED.fetch_or(4, Relaxed);
}

/// `request` is the address of the entry to add, in hexadecimal, or 0 for none.
pub fn set_extra(request: &str) {
    EXTRA.store(u64::from_str_radix(request, 16).unwrap_or(0), Relaxed);
    if NEW_OBJECT_ORIGINAL.load(Acquire).is_null() {
        let hooked = hook(NEW_OBJECT, new_object, &NEW_OBJECT_ORIGINAL)
            && hook(FIND_METHOD, find_method, &FIND_METHOD_ORIGINAL);
        log(&format!("page of podcasts hooked: {hooked}"));
    }
    log(&format!("last time: {:x}", APPENDED.swap(0, Relaxed)));
}

fn hook(place: usize, detour: Function, original: &AtomicPtr<c_void>) -> bool {
    // SAFETY: the place is a function of the only game build this runs on, and the detour hands on
    // the four register arguments.
    unsafe {
        let target = sys::getGameBase().byte_add(place);
        let start = *target.cast::<[u8; 16]>();
        let module = radios::own_module().cast();
        let detour = detour as *mut c_void;
        sys::hookInstall(module, target, detour, original.as_ptr(), start.as_ptr().cast(), 16) != 0
    }
}
