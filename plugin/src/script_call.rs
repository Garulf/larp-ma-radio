// SPDX-License-Identifier: GPL-3.0-or-later
//! The questions that the game's scripts ask the game.

use crate::hook::Original;
use std::ffi::c_void;

/// How a script calls the game. Each argument and answer takes eight bytes. A negative count asks
/// the function for its name instead.
#[repr(C)]
pub struct Call {
    pub arguments: *const u64,
    answers: *mut u64,
    argument_count: i32,
    answer_count: i32,
}

pub type Native = unsafe extern "system" fn(&Call);

/// The game's own answer, as a script would get it.
pub fn ask(original: &Original, arguments: &[u32]) -> u32 {
    let arguments: Vec<u64> = arguments.iter().map(|bits| u64::from(*bits)).collect();
    let mut answer = 0;
    let call = Call::new(&arguments, std::slice::from_mut(&mut answer));
    call.hand_on(original);
    answer as u32
}

impl Call {
    pub fn new(arguments: &[u64], answers: &mut [u64]) -> Self {
        Self {
            arguments: arguments.as_ptr(),
            answers: answers.as_mut_ptr(),
            argument_count: arguments.len() as i32,
            answer_count: answers.len() as i32,
        }
    }

    /// The arguments' bits, unless this is not a real call.
    pub fn arguments<const N: usize>(&self) -> Option<[u64; N]> {
        let enough = usize::try_from(self.argument_count).is_ok_and(|count| count >= N);
        // SAFETY: the script passes as many arguments as it says.
        enough.then(|| unsafe { self.arguments.cast::<[u64; N]>().read_unaligned() })
    }

    /// What the game has answered.
    pub fn answered(&self) -> Option<u32> {
        // SAFETY: the script has room for as many answers as it says.
        (self.answer_count > 0).then(|| unsafe { self.answers.read_unaligned() as u32 })
    }

    pub fn answer(&self, bits: u32) {
        // SAFETY: only called for functions that have an answer, for which the script has room.
        unsafe { self.answers.write_unaligned(bits.into()) }
    }

    pub fn hand_on(&self, original: &Original) {
        let Some(original) = original.get() else { return };
        // SAFETY: this is the game's function as it was, with the script's own call.
        unsafe { std::mem::transmute::<*mut c_void, Native>(original)(self) }
    }
}
