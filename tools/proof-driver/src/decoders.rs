// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows which of the game's sound decoders are read from, and puts a tone into one of them.

use crate::log;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::time::Duration;
use vicehook::sys;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

/// The functions of the game's Opus decoders. The mod hooks two of them, so this gets in between by
/// changing the table: the one that hands over the next piece of a sound, and the one that takes
/// 16-bit samples and says how many it got.
const TABLE: usize = 0x65f_4730;
const SUBMIT: usize = 0x20;
const READ_SAMPLES: usize = 0x48;
const SLOT_OF_PIECE: usize = 0x28;
const PERIOD: u64 = 100;

type ReadSamples = unsafe extern "system" fn(u64, *mut i16, u32) -> u32;
type Submit = unsafe extern "system" fn(u64, *const u8) -> u64;

#[derive(Default)]
struct Use {
    calls: u32,
    samples: u64,
    most: u16,
    energy: f64,
    asked: u32,
}

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SUBMITTING: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// How often each slot had a new piece, with the last decoder it was for.
static PIECES: Mutex<BTreeMap<i32, (u32, u64)>> = Mutex::new(BTreeMap::new());
static USES: Mutex<BTreeMap<u64, Use>> = Mutex::new(BTreeMap::new());
static TONE_IN: AtomicU64 = AtomicU64::new(0);
static PHASE: AtomicU64 = AtomicU64::new(0);

/// Lists the decoders that are read within two seconds, and the pieces handed over until then.
pub fn list() {
    if !hook() {
        return log("the decoders' table can't be changed");
    }
    USES.lock().unwrap().clear();
    let pieces = std::mem::take(&mut *PIECES.lock().unwrap());
    log(&format!("pieces by slot since the last list: {pieces:x?}"));
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        let uses = std::mem::take(&mut *USES.lock().unwrap());
        for (decoder, used) in &uses {
            let Use { calls, samples, most, energy, asked } = used;
            let rms = (energy / *samples as f64).sqrt() / 32768.0;
            log(&format!(
                "decoder {decoder:#x}: {samples} samples in {calls} calls, asked for {asked}, peak {most}, rms {rms:.4}"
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
    // SAFETY: both functions take and give what the game's do.
    unsafe {
        put_before(&ORIGINAL, READ_SAMPLES, read_samples as *mut c_void)
            && put_before(&SUBMITTING, SUBMIT, submit as *mut c_void)
    }
}

/// # Safety
/// `ours` must take and give what the game's function in that place does.
unsafe fn put_before(
    original: &'static AtomicPtr<c_void>,
    place: usize,
    ours: *mut c_void,
) -> bool {
    if !original.load(Ordering::Acquire).is_null() {
        return true;
    }
    let mut protection = 0;
    // SAFETY: the mod has checked the game's version, so the table is there.
    unsafe {
        let entry = sys::getGameBase().byte_add(TABLE + place).cast::<*mut c_void>();
        let size = size_of::<*mut c_void>();
        if VirtualProtect(entry.cast(), size, PAGE_READWRITE, &mut protection) == 0 {
            return false;
        }
        original.store(*entry, Ordering::Release);
        AtomicPtr::from_ptr(entry).store(ours, Ordering::Release);
        VirtualProtect(entry.cast(), size, protection, &mut protection) != 0
    }
}

unsafe extern "system" fn submit(decoder: u64, piece: *const u8) -> u64 {
    // SAFETY: the game's callers fill in more than that.
    let slot = unsafe { piece.add(SLOT_OF_PIECE).cast::<i32>().read_unaligned() };
    let mut pieces = PIECES.lock().unwrap();
    let (count, last) = pieces.entry(slot).or_default();
    (*count, *last) = (*count + 1, decoder);
    drop(pieces);
    // SAFETY: this is the game's function as it was, with the game's own arguments.
    unsafe {
        let original: Submit = std::mem::transmute(SUBMITTING.load(Ordering::Acquire));
        original(decoder, piece)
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
    used.energy += samples.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>();
    used.most = samples.iter().map(|sample| sample.unsigned_abs()).fold(used.most, u16::max);
    got
}
