// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game's scripts ask the game about podcasts. Its own podcasts are all on one station.
//! While an episode of ours is on, the game plays the carrier's music there, whose sound is
//! replaced, and the questions about the station are answered from the tape.

use crate::hook::Original;
use crate::script_call::{Call, Native, ask};
use larp_ma_radio::podcast_page::{KEPT, put_into_lookup};
use larp_ma_radio::podcasts::STATION;
use larp_ma_radio::signatures::*;
use larp_ma_radio::tape::Tape;
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HMODULE;

static TAPE: OnceLock<Arc<Tape>> = OnceLock::new();

static PLAY: Original = Original::new();
static MISSING: Original = Original::new();
static TRACK: Original = Original::new();
static LENGTH: Original = Original::new();
static POSITION: Original = Original::new();
static JUMP: Original = Original::new();
static SKIP: Original = Original::new();

/// What the functions that change the position answer.
const DONE: u32 = 1;

/// Lets the scripts play the tape's episodes, if the game's code is as expected.
pub fn attach(module: HMODULE, tape: Arc<Tape>) -> bool {
    let hooks: [(&'static Original, Function, Native); 7] = [
        (&PLAY, PLAY_EPISODE, play_episode),
        (&MISSING, IS_MISSING, is_missing),
        (&TRACK, CURRENT_TRACK, current_track),
        (&LENGTH, TRACK_LENGTH, track_length),
        (&POSITION, TRACK_POSITION, track_position),
        (&JUMP, GO_TO, go_to),
        (&SKIP, SKIP_BY, skip_by),
    ];
    let hooks = hooks.map(|(original, game, ours)| (original, game, ours as *const c_void));
    // SAFETY: scripts call all of these with a pointer to a `Call`.
    let hooked = unsafe { crate::hook::attach(module, hooks) };
    hooked && TAPE.set(tape).is_ok()
}

/// Whether the podcasts' station plays an episode of ours and not one of the game's.
pub fn is_ours_on() -> bool {
    TAPE.get().is_some_and(|tape| tape.on().is_some())
}

/// Keeps the carrier's music on under an episode of ours. Loading a save ends it, and it would end
/// by itself after two hours.
#[derive(Default)]
pub struct CarrierKeeper {
    last_step: Option<Instant>,
}

impl CarrierKeeper {
    pub fn keep_on(&mut self, now: Instant) {
        const PATIENCE: Duration = Duration::from_secs(3);
        const NEARLY_OVER: f32 = 60.0;
        const START: f32 = 0.0;
        if self.last_step.is_some_and(|last| now - last < PATIENCE) {
            return;
        }
        self.last_step = Some(now);
        if ask(&TRACK, &[STATION]) != CARRIER_LIST {
            return start_carrier();
        }
        let [length, position] =
            [&LENGTH, &POSITION].map(|question| f32::from_bits(ask(question, &[STATION])));
        if length > 0.0 && position > length - NEARLY_OVER {
            ask(&JUMP, &[STATION, START.to_bits()]);
        }
    }
}

fn start_carrier() {
    const AS_FOR_ANY_EPISODE: u32 = 1;
    const AT_ONCE: u32 = 1;
    ask(&PLAY, &[STATION, CARRIER_LIST, AS_FOR_ANY_EPISODE, AT_ONCE]);
}

impl Call {
    fn put_into_lookup(&self, asked: u32, on: u32) -> bool {
        // SAFETY: the arguments are on the script's stack, above what the calling method keeps.
        // Only one method asks this, and it keeps more than that.
        let kept = unsafe { &mut *self.arguments.sub(KEPT).cast_mut().cast::<[u64; KEPT]>() };
        put_into_lookup(kept, asked, on)
    }

    /// The tape, if the script asks about the podcasts and one of ours is on.
    fn about_ours(&self) -> Option<&'static Tape> {
        let [station] = self.arguments()?;
        TAPE.get()
            .filter(|tape| station as u32 == STATION && tape.on().is_some())
            .map(|tape| &**tape)
    }
}

/// The script passes on the chosen episode, to be played at once, and then those that follow it.
unsafe extern "system" fn play_episode(call: &Call) {
    if let (Some([station, episode, _, at_once]), Some(tape)) = (call.arguments(), TAPE.get())
        && station as u32 == STATION
    {
        let (episode, at_once) = (episode as u32, at_once as u32 != 0);
        let ours = if at_once { tape.play(episode, Instant::now()) } else { tape.then(episode) };
        if ours {
            if at_once {
                start_carrier();
            }
            return;
        }
        if at_once {
            tape.eject();
        }
    }
    call.hand_on(&PLAY);
}

unsafe extern "system" fn is_missing(call: &Call) {
    let is_ours = |[station, episode]: [u64; 2]| {
        let tape = TAPE.get().filter(|_| station as u32 == STATION);
        tape.is_some_and(|tape| {
            let asked = episode as u32;
            tape.has(asked) || tape.on().is_some_and(|on| call.put_into_lookup(asked, on))
        })
    };
    match call.arguments().is_some_and(is_ours) {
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
    match (call.about_ours(), call.arguments()) {
        (Some(tape), Some([_, seconds])) => {
            tape.go_to(f32::from_bits(seconds as u32), Instant::now());
            call.answer(DONE);
        }
        _ => call.hand_on(&JUMP),
    }
}

unsafe extern "system" fn skip_by(call: &Call) {
    match (call.about_ours(), call.arguments()) {
        (Some(tape), Some([_, seconds])) => {
            tape.skip(f32::from_bits(seconds as u32));
            call.answer(DONE);
        }
        _ => call.hand_on(&SKIP),
    }
}
