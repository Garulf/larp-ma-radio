// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game's scripts ask the game about podcasts. Its own podcasts are all on one station.
//! While an episode of ours is on, the radio is tuned to a hidden station of ours instead, and the
//! scripts are told that it is theirs.

use crate::hook::Original;
use larp_ma_radio::signatures::*;
use larp_ma_radio::tape::Tape;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;
use windows_sys::Win32::Foundation::HMODULE;

const PODCASTS: u32 = 0x4854_8c26;

/// How a script calls the game. Each argument and answer takes eight bytes. A negative count asks
/// the function for its name instead.
#[repr(C)]
struct Call {
    arguments: *const u64,
    answers: *mut u64,
    argument_count: i32,
    answer_count: i32,
}

type Native = unsafe extern "system" fn(&Call);

struct Ours {
    tape: Arc<Tape>,
    station: u32,
}

static OURS: OnceLock<Ours> = OnceLock::new();
/// The radio that a script last switched, which is the one it then starts an episode on.
static RADIO: Mutex<Option<[u64; 2]>> = Mutex::new(None);

static SWITCH: Original = Original::new();
static TUNE: Original = Original::new();
static STATION: Original = Original::new();
static PLAY: Original = Original::new();
static MISSING: Original = Original::new();
static TRACK: Original = Original::new();
static LENGTH: Original = Original::new();
static POSITION: Original = Original::new();
static JUMP: Original = Original::new();

/// Lets the scripts play the tape's episodes on `station`, if the game's code is as expected.
pub fn attach(module: HMODULE, tape: Arc<Tape>, station: u32) -> bool {
    let hooks: [(&'static Original, Function, Native); 9] = [
        (&SWITCH, SWITCH_RADIO, switch_radio),
        (&TUNE, TUNE_RADIO, tune_radio),
        (&STATION, STATION_OF_RADIO, station_of_radio),
        (&PLAY, PLAY_EPISODE, play_episode),
        (&MISSING, IS_MISSING, is_missing),
        (&TRACK, CURRENT_TRACK, current_track),
        (&LENGTH, TRACK_LENGTH, track_length),
        (&POSITION, TRACK_POSITION, track_position),
        (&JUMP, GO_TO, go_to),
    ];
    // SAFETY: scripts call all of these with a pointer to a `Call`.
    let hooked = hooks.into_iter().all(|(original, game, ours)| unsafe {
        original.hook(module, game, ours as *const c_void)
    });
    hooked && OURS.set(Ours { tape, station }).is_ok()
}

impl Call {
    /// The arguments' bits, unless this is not a real call.
    fn arguments<const N: usize>(&self) -> Option<[u64; N]> {
        let enough = usize::try_from(self.argument_count).is_ok_and(|count| count >= N);
        // SAFETY: the script passes as many arguments as it says.
        enough.then(|| unsafe { self.arguments.cast::<[u64; N]>().read_unaligned() })
    }

    fn answer(&self, bits: u32) {
        // SAFETY: only called for functions that have an answer, for which the script has room.
        unsafe { self.answers.write_unaligned(bits.into()) }
    }

    fn hand_on(&self, original: &Original) {
        let Some(original) = original.get() else { return };
        // SAFETY: this is the game's function as it was, with the script's own call.
        unsafe { std::mem::transmute::<*mut c_void, Native>(original)(self) }
    }

    /// The tape, if the script asks about the podcasts and one of ours is on.
    fn about_ours(&self) -> Option<&'static Tape> {
        let [station] = self.arguments()?;
        let ours = OURS.get().filter(|ours| station as u32 == PODCASTS && ours.tape.on().is_some());
        ours.map(|ours| &*ours.tape)
    }
}

fn note_radio(call: &Call) {
    if let Some(radio) = call.arguments::<2>() {
        *RADIO.lock().unwrap_or_else(PoisonError::into_inner) = Some(radio);
    }
}

unsafe extern "system" fn switch_radio(call: &Call) {
    note_radio(call);
    call.hand_on(&SWITCH);
}

unsafe extern "system" fn tune_radio(call: &Call) {
    note_radio(call);
    call.hand_on(&TUNE);
}

unsafe extern "system" fn station_of_radio(call: &Call) {
    let asked = call.arguments::<2>().is_some();
    call.hand_on(&STATION);
    // SAFETY: the game's function has just put its answer there.
    let station = || unsafe { call.answers.read_unaligned() } as u32;
    if asked && OURS.get().is_some_and(|ours| ours.station == station()) {
        call.answer(PODCASTS);
    }
}

unsafe extern "system" fn play_episode(call: &Call) {
    if let (Some([station, episode]), Some(ours)) = (call.arguments(), OURS.get())
        && station as u32 == PODCASTS
    {
        if ours.tape.play(episode as u32, Instant::now()) {
            return tune_to(ours.station);
        }
        ours.tape.eject();
    }
    call.hand_on(&PLAY);
}

fn tune_to(station: u32) {
    let Some(radio) = *RADIO.lock().unwrap_or_else(PoisonError::into_inner) else { return };
    let arguments = [radio[0], radio[1], station.into()];
    let mut answer = 0;
    let call = Call {
        arguments: arguments.as_ptr(),
        answers: &mut answer,
        argument_count: arguments.len() as i32,
        answer_count: 1,
    };
    call.hand_on(&TUNE);
}

unsafe extern "system" fn is_missing(call: &Call) {
    let known = |[station, episode]: [u64; 2]| {
        station as u32 == PODCASTS && OURS.get().is_some_and(|ours| ours.tape.has(episode as u32))
    };
    match call.arguments().is_some_and(known) {
        true => call.answer(0),
        false => call.hand_on(&MISSING),
    }
}

unsafe extern "system" fn current_track(call: &Call) {
    match call.about_ours().and_then(Tape::on) {
        Some(episode) => call.answer(episode),
        None => call.hand_on(&TRACK),
    }
}

unsafe extern "system" fn track_length(call: &Call) {
    match call.about_ours() {
        Some(tape) => call.answer(tape.length().to_bits()),
        None => call.hand_on(&LENGTH),
    }
}

unsafe extern "system" fn track_position(call: &Call) {
    match call.about_ours() {
        Some(tape) => call.answer(tape.position().to_bits()),
        None => call.hand_on(&POSITION),
    }
}

unsafe extern "system" fn go_to(call: &Call) {
    const DONE: u32 = 1;
    match (call.about_ours(), call.arguments()) {
        (Some(tape), Some([_, seconds])) => {
            tape.go_to(f32::from_bits(seconds as u32), Instant::now());
            call.answer(DONE);
        }
        _ => call.hand_on(&JUMP),
    }
}
