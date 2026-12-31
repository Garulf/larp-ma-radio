// SPDX-License-Identifier: GPL-3.0-or-later
//! Functions of ours in front of the game's.

use larp_ma_radio::signatures::Function;
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use vicehook::sys;
use windows_sys::Win32::Foundation::HMODULE;

/// Where to call a function of the game's that ours stands in front of.
pub struct Original(AtomicPtr<c_void>);

impl Original {
    pub const fn new() -> Self {
        Self(AtomicPtr::new(std::ptr::null_mut()))
    }

    /// None until the hook is in place.
    pub fn get(&self) -> Option<*mut c_void> {
        Some(self.0.load(Ordering::Acquire)).filter(|original| !original.is_null())
    }

    /// Puts `ours` in front of the game's function, if its code is as expected.
    ///
    /// # Safety
    /// `ours` must be a function that takes and gives what the game's does.
    unsafe fn hook(&'static self, module: HMODULE, game: Function, ours: *const c_void) -> bool {
        // SAFETY: ViceHook only hooks code that starts as expected, and `self` lives as long as
        // the hook.
        unsafe {
            sys::hookInstall(
                module.cast(),
                sys::getGameBase().byte_add(game.place as usize),
                ours.cast_mut(),
                self.0.as_ptr(),
                game.start.as_ptr().cast(),
                game.start.len() as i32,
            ) != 0
        }
    }
}

/// # Safety
/// Each detour must have the calling convention and signature of its target.
pub unsafe fn attach(
    module: HMODULE,
    hooks: impl IntoIterator<Item = (&'static Original, Function, *const c_void)>,
) -> bool {
    crate::install::group(
        hooks,
        || vicehook::wait(0),
        |(original, game, ours)| {
            // SAFETY: the caller matched each detour to its target.
            unsafe { original.hook(module, game, ours) }
        },
    )
}
