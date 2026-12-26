// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows which of the game's sound decoders are read from, and puts a tone into one of them.

use crate::log;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::time::Duration;
use vicehook::sys;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW,
};

/// Takes 16-bit samples out of an Opus decoder and says how many it got.
const READ_SAMPLES: usize = 0x4da_d0c0;
const START: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x01, 0x4c, 0x8d, 0x0d, 0x60, 0xe8, 0x15, 0x01,
];
const PERIOD: u64 = 100;

type ReadSamples = unsafe extern "system" fn(u64, *mut i16, u32) -> u32;

#[derive(Default)]
struct Use {
    calls: u32,
    samples: u64,
    most: u16,
    asked: u32,
}

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static USES: Mutex<BTreeMap<u64, Use>> = Mutex::new(BTreeMap::new());
static TONE_IN: AtomicU64 = AtomicU64::new(0);
static PHASE: AtomicU64 = AtomicU64::new(0);

/// Lists the decoders that are read within two seconds.
pub fn list() {
    if !hook() {
        return log("the decoder's code differs");
    }
    USES.lock().unwrap().clear();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        let uses = std::mem::take(&mut *USES.lock().unwrap());
        for (decoder, used) in &uses {
            let Use { calls, samples, most, asked } = used;
            log(&format!(
                "decoder {decoder:#x}: {samples} samples in {calls} calls, asked for {asked}, peak {most}"
            ));
        }
        log(&format!("decoders: {}", uses.len()));
    });
}

/// Puts a tone into the decoder at this address, or into none for 0.
pub fn tone(place: &str) {
    let decoder = u64::from_str_radix(place.trim_start_matches("0x"), 16).unwrap_or(0);
    TONE_IN.store(decoder, Ordering::Relaxed);
    log(&format!("tone in {decoder:#x}: {}", hook()));
}

fn hook() -> bool {
    if !ORIGINAL.load(Ordering::Acquire).is_null() {
        return true;
    }
    let mut module = std::ptr::null_mut();
    // SAFETY: ViceHook only hooks code that starts as expected, and `read_samples` takes and gives
    // what the game's function does.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            hook as *const () as *const u16,
            &mut module,
        );
        sys::hookInstall(
            module.cast(),
            sys::getGameBase().byte_add(READ_SAMPLES),
            read_samples as *mut c_void,
            ORIGINAL.as_ptr(),
            START.as_ptr().cast(),
            START.len() as i32,
        ) != 0
    }
}

unsafe extern "system" fn read_samples(decoder: u64, out: *mut i16, count: u32) -> u32 {
    // SAFETY: this is the game's function as it was, with the game's own arguments.
    let got = unsafe {
        let original: ReadSamples = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        original(decoder, out, count)
    };
    // SAFETY: the game's function has just written this many.
    let samples = unsafe { std::slice::from_raw_parts_mut(out, got as usize) };
    if TONE_IN.load(Ordering::Relaxed) == decoder {
        let start = PHASE.fetch_add(got.into(), Ordering::Relaxed);
        for (sample, at) in samples.iter_mut().zip(start..) {
            *sample = if at % PERIOD < PERIOD / 2 { 6000 } else { -6000 };
        }
    }
    let mut uses = USES.lock().unwrap();
    let used = uses.entry(decoder).or_default();
    used.calls += 1;
    used.samples += u64::from(got);
    used.asked = count;
    used.most = samples.iter().map(|sample| sample.unsigned_abs()).fold(used.most, u16::max);
    got
}
