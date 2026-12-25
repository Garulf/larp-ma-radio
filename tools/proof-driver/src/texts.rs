// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes which texts the game looks up, and which of its code asks for them.

use crate::{log, radios};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};
use vicehook::sys;
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;

/// The part of the lookup that takes a label, since ViceHook has the lookup itself hooked.
const LABEL_LOOKUP: u64 = 0x375_82f0;
const SECONDS: u32 = 4;
const CALLERS: usize = 10;

type Lookup = unsafe extern "system" fn(u64, u64, u64, u64) -> u64;

struct Asked {
    arguments: [u64; 4],
    callers: [u64; CALLERS],
}

/// The first lookup of each text, by the second argument.
static NOTED: Mutex<Option<BTreeMap<u64, Asked>>> = Mutex::new(None);
static GAME_LOOKUP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe extern "system" fn looked_up(a: u64, b: u64, c: u64, d: u64) -> u64 {
    if let Ok(mut noted) = NOTED.try_lock()
        && let Some(noted) = noted.as_mut()
        && noted.len() < 4000
    {
        noted.entry(b).or_insert_with(|| {
            let mut callers = [0u64; CALLERS];
            // SAFETY: the array holds that many addresses.
            unsafe {
                RtlCaptureStackBackTrace(
                    1,
                    CALLERS as u32,
                    callers.as_mut_ptr().cast(),
                    std::ptr::null_mut(),
                );
            }
            Asked { arguments: [a, b, c, d], callers }
        });
    }
    // SAFETY: ViceHook set it to call the game's code as it was, with the game's own arguments.
    unsafe {
        let original = GAME_LOOKUP.load(Ordering::Acquire);
        std::mem::transmute::<*mut c_void, Lookup>(original)(a, b, c, d)
    }
}

pub fn note() {
    if GAME_LOOKUP.load(Ordering::Acquire).is_null() && !hook() {
        return log("the text lookup can't be hooked");
    }
    *NOTED.lock().unwrap() = Some(BTreeMap::new());
    vicehook::wait(SECONDS * 1000);
    let noted = NOTED.lock().unwrap().take().unwrap_or_default();
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() } as u64;
    log(&format!("{} different texts", noted.len()));
    for Asked { arguments: [a, b, c, d], callers } in noted.values() {
        let text = text_of(*b as u32);
        let callers = callers.map(|caller| format!("{:x}", caller.wrapping_sub(base))).join(" ");
        log(&format!(
            "text {:08x} {text:?} args {a:x} {b:x} {c:x} {d:x} from {callers}",
            *b as u32
        ));
    }
}

fn hook() -> bool {
    // SAFETY: the place is a function of the only game build this runs on, and the detour hands on
    // every register argument.
    unsafe {
        let lookup = sys::getGameBase().byte_add(LABEL_LOOKUP as usize);
        let start = *lookup.cast::<[u8; 16]>();
        let id = sys::hookInstall(
            radios::own_module().cast(),
            lookup,
            looked_up as *mut c_void,
            GAME_LOOKUP.as_ptr(),
            start.as_ptr().cast(),
            start.len() as i32,
        );
        id != 0
    }
}

fn text_of(label: u32) -> String {
    let mut text = [0u8; 200];
    // SAFETY: the buffer's length is passed with it.
    let length = unsafe { sys::textLabelGet(label, text.as_mut_ptr().cast(), text.len() as i32) };
    let length = (length.max(0) as usize).min(text.len() - 1);
    String::from_utf8_lossy(&text[..length]).into_owned()
}

pub fn set(request: &str) -> Option<()> {
    let (label, text) = request.split_once(' ')?;
    let label = u32::from_str_radix(label, 16).ok()?;
    let text = std::ffi::CString::new(text).ok()?;
    // SAFETY: ViceHook copies the text, which ends in a zero.
    (unsafe { sys::textLabelSet(label, text.as_ptr()) } != 0).then_some(())
}
