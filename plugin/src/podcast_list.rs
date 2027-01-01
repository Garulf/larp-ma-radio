// SPDX-License-Identifier: GPL-3.0-or-later
//! Adds our shows to the wheel's On demand page while the game's script lists its own.

use crate::hook::Original;
use crate::live_game::read_memory;
use larp_ma_radio::podcast_page::{Entry, Refusal, ScriptMemory, append, has_free_block, types};
use larp_ma_radio::signatures::{
    ALL_OBJECTS, ALL_OBJECTS_SIZE, FIND_METHOD, Function, NEW_ARRAY, NEW_OBJECT, TAKE_MEMORY,
};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use vicehook::sys;
use windows_sys::Win32::Foundation::HMODULE;

/// The game passes the address of this place in the script's module along with a new object.
const PASSED_ALONG: u64 = 0x45_c698;
/// Of the scripts' memory, new objects take up 2 MB somewhere. A list has a byte for every 512
/// bytes that may point from an old object to a new one.
const NEW_OBJECTS: u64 = 0xabc_e178;
const NEW_OBJECTS_SIZE: u64 = 0x20_0000;
const MARKS: u64 = 0xabc_e1f8;

type MakeObject = unsafe extern "system" fn(*mut u64, u64, u64, u64) -> u64;
type FindMethod = unsafe extern "system" fn(u64, u64, u64, u64) -> u64;
type MakeArray = unsafe extern "system" fn(u64, u32) -> u64;

struct Ours {
    entries: Vec<Entry>,
    find_thread: FindThread,
    log: Sender<String>,
}

static OURS: OnceLock<Ours> = OnceLock::new();
static MAKE: Original = Original::new();
static FIND: Original = Original::new();
static MODULE: AtomicU64 = AtomicU64::new(0);
static PAGE: AtomicU64 = AtomicU64::new(0);
/// How many shows the script has made for the page so far.
static SHOWS: AtomicU32 = AtomicU32::new(0);

/// Shows the entries on the page from now on, if the game's code is as expected.
pub fn attach(module: HMODULE, entries: Vec<Entry>, log: Sender<String>) -> bool {
    let Some(find_thread) = how_to_find_thread() else { return false };
    // SAFETY: both of ours take and give what the game's do.
    let hooked = is_as_expected(NEW_ARRAY)
        && is_as_expected(TAKE_MEMORY)
        && unsafe {
            crate::hook::attach(
                module,
                [
                    (&MAKE, NEW_OBJECT, new_object as *const c_void),
                    (&FIND, FIND_METHOD, find_method as *const c_void),
                ],
            )
        };
    hooked && OURS.set(Ours { entries, find_thread, log }).is_ok()
}

fn game(place: u64) -> u64 {
    // SAFETY: a plain query of ViceHook.
    unsafe { sys::getGameBase() as u64 + place }
}

fn is_as_expected(function: Function) -> bool {
    let mut start = [0; 16];
    read_memory(game(function.place), &mut start) && start == function.start
}

unsafe extern "system" fn new_object(out: *mut u64, kind: u64, c: u64, d: u64) -> u64 {
    let Some(original) = MAKE.get() else { return 0 };
    // SAFETY: the game's own call, handed on. It puts the object where `out` says.
    let (result, object) = unsafe {
        let make = std::mem::transmute::<*mut c_void, MakeObject>(original);
        (make(out, kind, c, d), out.read())
    };
    if OURS.get().is_none() {
        return result;
    }
    let module = c.wrapping_sub(PASSED_ALONG);
    match kind.wrapping_sub(module) {
        types::PAGE => {
            MODULE.store(module, Relaxed);
            PAGE.store(object, Relaxed);
            SHOWS.store(0, Relaxed);
        }
        types::SHOW if PAGE.load(Relaxed) != 0 && MODULE.load(Relaxed) == module => {
            _ = SHOWS.fetch_add(1, Relaxed)
        }
        _ => {}
    }
    result
}

/// The script looks for the methods that fill the lists as it goes. The first method of anything
/// else means that the page's list is complete, and nothing has read it yet.
unsafe extern "system" fn find_method(kind: u64, b: u64, c: u64, d: u64) -> u64 {
    const FILLING: [u64; 3] = [types::PAGE, types::TILES, types::EPISODES];
    let module = MODULE.load(Relaxed);
    if SHOWS.load(Relaxed) > 0 && !FILLING.contains(&kind.wrapping_sub(module)) {
        let count = SHOWS.swap(0, Relaxed);
        if let Some(ours) = OURS.get() {
            let result =
                append(&mut Live { module }, module, PAGE.load(Relaxed), count, &ours.entries);
            report(&ours.log, result);
        }
    }
    let Some(original) = FIND.get() else { return 0 };
    // SAFETY: the game's own call, handed on.
    unsafe { std::mem::transmute::<*mut c_void, FindMethod>(original)(kind, b, c, d) }
}

fn report(log: &Sender<String>, result: Result<(), Refusal>) {
    if let Err(refusal) = result {
        let _ = log.send(format!("the podcasts were not listed: {refusal:?}"));
    }
}

/// The scripts' memory, for use on the thread that runs them.
struct Live {
    module: u64,
}

impl ScriptMemory for Live {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        read_memory(address, out)
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> bool {
        // SAFETY: `append` writes only into objects it has just made and into the page's list,
        // which it has read, on the thread that they belong to.
        unsafe { (address as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) }
        true
    }

    fn has_room(&mut self, bytes: usize) -> bool {
        let Some(ours) = OURS.get() else { return false };
        // SAFETY: `attach` found the function in the game's code.
        let thread = read_word(unsafe { (ours.find_thread)() } as u64);
        thread.is_some_and(|thread| has_free_block(read_word, thread, bytes))
    }

    fn object(&mut self, kind: u64) -> Option<u64> {
        let make = MAKE.get()?;
        let mut object = 0;
        // SAFETY: this is how the script's own code makes one of a type in its module.
        unsafe {
            let make = std::mem::transmute::<*mut c_void, MakeObject>(make);
            make(&mut object, kind, self.module + PASSED_ALONG, 0);
        }
        (object != 0).then_some(object)
    }

    fn array(&mut self, of: u64, length: u32) -> Option<u64> {
        // SAFETY: `attach` checked the code, which takes a type and a length.
        let array = unsafe {
            let make: MakeArray = std::mem::transmute(game(NEW_ARRAY.place));
            make(of, length)
        };
        (array != 0).then_some(array)
    }

    fn link(&mut self, place: u64, object: u64) -> bool {
        let words = [NEW_OBJECTS, ALL_OBJECTS, MARKS].map(|place| read_word(game(place)));
        let [Some(new), Some(all), Some(marks)] = words else { return false };
        let is_new = (new..new + NEW_OBJECTS_SIZE).contains(&object);
        let is_old = (all..all + ALL_OBJECTS_SIZE).contains(&place);
        if is_new && is_old {
            self.write(marks + ((place - all) >> 9), &[1]);
        }
        self.write(place, &object.to_le_bytes())
    }
}

fn read_word(address: u64) -> Option<u64> {
    let mut word = [0; 8];
    read_memory(address, &mut word).then(|| u64::from_le_bytes(word))
}

/// How the game's code gets at what it keeps for the thread that it runs on.
type FindThread = unsafe extern "system" fn() -> *const u64;

/// The game finds the place itself. Where larp loads the game like a library, it has replaced this
/// with a call to a function of its own.
fn how_to_find_thread() -> Option<FindThread> {
    const PLACE: u64 = 0x3e2_07e0;
    const BY_ITSELF: [u8; 9] = [0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0, 0, 0];
    let mut code = [0; 9];
    read_memory(game(PLACE), &mut code).then_some(())?;
    match code {
        BY_ITSELF => Some(first_thread_slot),
        [0xe8, a, b, c, d, 0x0f, 0x1f, 0x40, 0x00] => {
            const CALL_LENGTH: u64 = 5;
            let distance = i64::from(i32::from_le_bytes([a, b, c, d]));
            let target = (game(PLACE) + CALL_LENGTH).checked_add_signed(distance)?;
            // SAFETY: larp's function takes nothing and gives the place in `rax`.
            Some(unsafe { std::mem::transmute::<u64, FindThread>(target) })
        }
        _ => None,
    }
}

unsafe extern "system" fn first_thread_slot() -> *const u64 {
    let slots;
    // SAFETY: Windows keeps the address of these slots there for every thread.
    unsafe {
        std::arch::asm!(
            "mov {}, gs:[0x58]",
            out(reg) slots,
            options(nostack, readonly, preserves_flags),
        );
    }
    slots
}
