// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes a field of a menu's data the way the game's scripts do.

use vicehook::sys;

/// Tells every menu that shows a field of a script's data that the field has changed.
const FIELD_CHANGED: usize = 0x44d_1200;

/// The same for a part of a menu's data that is an object of its own, like a tile.
const PART_CHANGED: usize = 0x151_7f10;

pub fn change_part(request: &str) -> Option<()> {
    let part = usize::from_str_radix(request, 16).ok()? as *const u8;
    // SAFETY: as in `change`.
    unsafe {
        let base = sys::getGameBase() as usize;
        let changed: unsafe extern "system" fn(*const u8) =
            std::mem::transmute(base + PART_CHANGED);
        changed(part);
    }
    Some(())
}

pub fn change(request: &str) -> Option<()> {
    let mut parts = request.split_whitespace();
    let model = u32::from_str_radix(parts.next()?, 16).ok()?;
    let field = usize::from_str_radix(parts.next()?, 16).ok()? as *mut u32;
    for value in parts {
        let value: u32 = value.parse().ok()?;
        // SAFETY: the tester gives the address of a field that is there while its menu is open, and
        // the scripts and this command take turns on the game's own thread.
        unsafe {
            let base = sys::getGameBase() as usize;
            let changed: unsafe extern "system" fn(u32, *const u32) =
                std::mem::transmute(base + FIELD_CHANGED);
            field.write_unaligned(value);
            changed(model, field);
        }
        vicehook::wait(0);
    }
    Some(())
}
