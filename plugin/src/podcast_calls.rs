// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game's scripts ask the game about podcasts. Its own podcasts are all on one station.
//! While an episode of ours is on, the game has nothing to play there, and the questions about the
//! station are answered from the tape.

use crate::hook::Original;
use larp_ma_radio::podcast_page::{KEPT, put_into_lookup};
use larp_ma_radio::podcasts::STATION;
use larp_ma_radio::signatures::*;
use larp_ma_radio::tape::Tape;
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use windows_sys::Win32::Foundation::HMODULE;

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
    // SAFETY: scripts call all of these with a pointer to a `Call`.
    let hooked = hooks.into_iter().all(|(original, game, ours)| unsafe {
        original.hook(module, game, ours as *const c_void)
    });
    hooked && TAPE.set(tape).is_ok()
}

/// Ends the game's own episode, which would go on under ours: only another one of the game's would
/// take its place.
pub fn end_the_games_episode() {
    const NEARLY: f32 = 0.05;
    if ask(&TRACK, &[STATION]) != 0 {
        let length = f32::from_bits(ask(&LENGTH, &[STATION]));
        ask(&JUMP, &[STATION, (length - NEARLY).max(0.0).to_bits()]);
    }
}

/// The game's own answer, as a script would get it.
fn ask(original: &Original, arguments: &[u32]) -> u32 {
    let arguments: Vec<u64> = arguments.iter().map(|bits| u64::from(*bits)).collect();
    let mut answer = 0;
    let argument_count = arguments.len() as i32;
    let call = Call {
        arguments: arguments.as_ptr(),
        answers: &mut answer,
        argument_count,
        answer_count: 1,
    };
    call.hand_on(original);
    answer as u32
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
