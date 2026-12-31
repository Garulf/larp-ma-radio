// SPDX-License-Identifier: GPL-3.0-or-later
//! Our stations' way into the game's sound engine. The game plays one of its own songs on each of
//! them, as on any station, and what its decoder gives is replaced by what Music Assistant sends.
//! So the engine treats it like the rest of its sounds.

use crate::hook::Original;
use crate::live_game::read_memory;
use crate::podcast_calls;
use larp_ma_radio::mix::Mixer;
use larp_ma_radio::player::SharedDeck;
use larp_ma_radio::reception::Reception;
use larp_ma_radio::signatures::*;
use larp_ma_radio::streams::Tracks;
use larp_ma_radio::taps::{Tapped, Taps};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::time::Instant;
use vicehook::sys;
use windows_sys::Win32::Foundation::HMODULE;

const RATE: u32 = 48000;

const SLOT_OF_PIECE: usize = 0x28;
const SLOT_SIZE: u64 = 0x868;
const MOST_SLOTS: i32 = 0x1000;

type SubmitPiece = unsafe extern "system" fn(u64, *const u8) -> u64;
type ReadSamples = unsafe extern "system" fn(u64, *mut i16, u32) -> u32;

static SUBMIT: Original = Original::new();
static READ: Original = Original::new();
static TAPS: Taps = Taps::new();
static OURS: RwLock<Tracks> = RwLock::new(Tracks::empty());
static SOUND: OnceLock<Sound> = OnceLock::new();

struct Sound {
    deck: SharedDeck,
    reception: Reception,
    mixer: Mutex<Mixer>,
}

/// Puts the sound on the deck into the game, if the game's code is as expected.
pub fn attach(module: HMODULE, deck: SharedDeck, reception: Reception) -> bool {
    let mixer = Mutex::new(Mixer::new(RATE));
    SOUND.set(Sound { deck, reception, mixer }).is_ok()
        // SAFETY: both take and give what the game's functions do.
        && unsafe {
            crate::hook::attach(
                module,
                [
                    (&READ, READ_SAMPLES, read_samples as *const c_void),
                    (&SUBMIT, SUBMIT_PIECE, submit_piece as *const c_void),
                ],
            )
        }
}

/// Our stations are here now, in the order of their numbers, and after them the podcasts' station.
/// They get no sound before this is known.
pub fn stations_are(ours: &[u64], podcasts: Option<u64>) {
    let mut tracks = Tracks::collect(ours, podcasts, read_memory);
    let mut known = OURS.write().unwrap_or_else(PoisonError::into_inner);
    std::mem::swap(&mut *known, &mut tracks);
}

unsafe extern "system" fn submit_piece(decoder: u64, piece: *const u8) -> u64 {
    // SAFETY: the game's callers fill in more than that.
    let slot = unsafe { piece.add(SLOT_OF_PIECE).cast::<i32>().read_unaligned() };
    match station_streaming_through(slot) {
        Some(station) => TAPS.assign(decoder, station),
        None => TAPS.release(decoder),
    }
    let Some(original) = SUBMIT.get() else { return 0 };
    // SAFETY: this is the game's function as it was, with the game's own arguments.
    unsafe { std::mem::transmute::<*mut c_void, SubmitPiece>(original)(decoder, piece) }
}

/// Which of our stations the place in memory is used by, unless the game plays its own there.
fn station_streaming_through(slot: i32) -> Option<usize> {
    let number = u64::try_from(slot).ok().filter(|_| slot < MOST_SLOTS)?;
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() as u64 };
    // SAFETY: the game has just loaded a sound into this place, so it and the table are there.
    let slot = unsafe {
        let slot = (*((base + SOUND_SLOTS) as *const u64)) + number * SLOT_SIZE;
        (*(slot as *const u64) == base + STREAMING_SLOT).then_some(slot)?
    };
    let ours = OURS.read().unwrap_or_else(PoisonError::into_inner);
    ours.station(slot, read_memory, podcast_calls::is_ours_on)
}

unsafe extern "system" fn read_samples(decoder: u64, out: *mut i16, count: u32) -> u32 {
    let Some(original) = READ.get() else { return 0 };
    // SAFETY: as in `submit_piece`.
    let got =
        unsafe { std::mem::transmute::<*mut c_void, ReadSamples>(original)(decoder, out, count) };
    if let Some(tapped) = TAPS.find(decoder) {
        // SAFETY: the game's function has just written this many.
        replace(tapped, unsafe { std::slice::from_raw_parts_mut(out, got as usize) });
    }
    got
}

fn replace(tapped: Tapped, samples: &mut [i16]) {
    samples.fill(0);
    let (Tapped::Station(station), Some(sound)) = (tapped, SOUND.get()) else { return };
    let (on_air, level, loudness) = {
        let deck = sound.deck.lock().unwrap_or_else(PoisonError::into_inner);
        (deck.on_air, deck.level, deck.loudness)
    };
    if on_air == Some(station) {
        let mut mixer = sound.mixer.lock().unwrap_or_else(PoisonError::into_inner);
        mixer.fill(Instant::now(), &mut sound.reception.audio(), level, loudness, samples);
    }
}
