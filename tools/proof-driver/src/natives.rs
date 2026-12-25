// SPDX-License-Identifier: GPL-3.0-or-later
//! Lists what the game's interpreted scripts ask of the game: function, arguments and answers.

use crate::log;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use vicehook::sys;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};

/// `lea rcx,[rsp+0a8h]; vzeroupper; call r15`, with the function in `r15`.
const CALL: usize = 0x3de_7503;
const CALL_CODE: [u8; 14] =
    [0x48, 0x8d, 0x8c, 0x24, 0xa8, 0, 0, 0, 0xc5, 0xf8, 0x77, 0x41, 0xff, 0xd7];
const SECONDS: u32 = 6;
const MOST: usize = 600_000;

#[repr(C)]
struct Context {
    arguments: *const u64,
    results: *const u64,
    argument_count: u32,
    result_count: u32,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone)]
struct Asked {
    function: u64,
    /// Behind which of the script's instructions.
    code: u64,
    module: u64,
    arguments: Vec<u64>,
    results: Vec<u64>,
}

/// A function of the game whose next caller's memory is to be logged, or 0.
static FRAME_OF: AtomicU64 = AtomicU64::new(0);
const SLOTS_BEFORE: usize = 48;

static ASKED: Mutex<Option<Vec<(Instant, Asked)>>> = Mutex::new(None);

/// Returns behind the two spare bytes, where both versions of the code go on, as a script may be
/// inside a call for long.
#[unsafe(naked)]
unsafe extern "system" fn call_noted() {
    core::arch::naked_asm!(
        "add qword ptr [rsp], 2",
        "lea rcx, [rsp + 0xb0]",
        "mov rdx, r15",
        "mov r8, rsi",
        "mov r9, [rsp + 0x58]",
        "vzeroupper",
        "jmp {note}",
        note = sym note,
    )
}

unsafe extern "system" fn note(context: *const Context, function: u64, code: u64, module: u64) {
    // SAFETY: the game's own call, and it keeps arguments and results where the context says.
    // The results may take the place of the arguments, so those are read first.
    unsafe {
        let read = |from: *const u64, count: u32| {
            (0..count.min(8) as usize).map(|at| from.add(at).read_unaligned()).collect::<Vec<_>>()
        };
        let arguments = read((*context).arguments, (*context).argument_count);
        let place = function - sys::getGameBase() as u64;
        if FRAME_OF.compare_exchange(place, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            let first = (*context).arguments.sub(SLOTS_BEFORE);
            for row in (0..SLOTS_BEFORE + 8).step_by(4) {
                let slots = [0, 1, 2, 3].map(|at| first.add(row + at).read_unaligned());
                log(&format!("frame {:3}: {slots:016x?}", row as isize - SLOTS_BEFORE as isize));
            }
        }
        let call: unsafe extern "system" fn(*const Context) = std::mem::transmute(function);
        call(context);
        let results = if (*context).results.is_null() {
            Vec::new()
        } else {
            read((*context).results, (*context).result_count)
        };
        if let Ok(mut asked) = ASKED.try_lock()
            && let Some(asked) = asked.as_mut()
            && asked.len() < MOST
        {
            let function = function - sys::getGameBase() as u64;
            asked.push((Instant::now(), Asked { function, code, module, arguments, results }));
        }
    }
}

/// Notes the calls of the next seconds in `natives.txt` beside the commands: each different one
/// once, with the first time it was made and how often. Of the first call to `frame_of`, the
/// memory around the arguments is logged too.
pub fn list(frame_of: &str) {
    FRAME_OF.store(u64::from_str_radix(frame_of, 16).unwrap_or(0), Ordering::Release);
    let start = Instant::now();
    *ASKED.lock().unwrap() = Some(Vec::with_capacity(MOST));
    if !swap_code(CALL_CODE, noting_code()) {
        return log("the calls can't be noted");
    }
    vicehook::wait(SECONDS * 1000);
    let restored = swap_code(noting_code(), CALL_CODE);
    let asked = ASKED.lock().unwrap().take().unwrap_or_default();
    let count = asked.len();
    let mut different: BTreeMap<Asked, (Instant, u32)> = BTreeMap::new();
    for (at, asked) in asked {
        different.entry(asked).or_insert((at, 0)).1 += 1;
    }
    let mut lines: Vec<_> = different.into_iter().collect();
    lines.sort_by_key(|(_, (at, _))| *at);
    let mut text = String::new();
    for (Asked { function, code, module, arguments, results }, (at, times)) in lines {
        let ms = at.duration_since(start).as_secs_f32() * 1000.0;
        let _ = writeln!(
            text,
            "{ms:.2} {function:x} {arguments:x?} -> {results:x?} x{times} at {code:x} in {module:x}"
        );
    }
    let commands = std::env::var_os("LARP_PROOF_COMMANDS").unwrap_or_default();
    let file = std::path::Path::new(&commands).with_file_name("natives.txt");
    let written = std::fs::write(file, text).is_ok();
    log(&format!("noted {count} calls, written {written}, restored {restored}"));
}

/// The code that sends the calls through `call_noted` instead.
fn noting_code() -> [u8; CALL_CODE.len()] {
    let mut code = [0x90; CALL_CODE.len()];
    code[..2].copy_from_slice(&[0x48, 0xb8]);
    code[2..10].copy_from_slice(&(call_noted as *const () as u64).to_le_bytes());
    code[10..12].copy_from_slice(&[0xff, 0xd0]);
    code
}

fn swap_code(from: [u8; CALL_CODE.len()], to: [u8; CALL_CODE.len()]) -> bool {
    // SAFETY: the place holds these whole instructions, checked here, and `rax` is free there. A
    // script on another thread may in theory pass during this short write.
    unsafe {
        let place = sys::getGameBase().byte_add(CALL).cast::<[u8; CALL_CODE.len()]>();
        let mut before = 0;
        if place.read() != from
            || VirtualProtect(place.cast(), to.len(), PAGE_EXECUTE_READWRITE, &mut before) == 0
        {
            return false;
        }
        place.write(to);
        VirtualProtect(place.cast(), to.len(), before, &mut before);
        true
    }
}
