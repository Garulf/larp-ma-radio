// SPDX-License-Identifier: GPL-3.0-or-later
//! The running game, seen from a ViceHook script.

use crate::registry::Game;
use crate::signatures::{
    GAME_VERSION, LOCK_ENTER, LOCK_LEAVE, LOCK_OBJECT, MANAGER_POINTER, STATION_ALLOCATE,
    STATION_CONSTRUCT, STATION_INITIALIZE, first_mismatch,
};
use std::ffi::c_void;
use vicehook::{natives::AUDIO, sys};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const STATION_SIZE: usize = 0x660;

type LockRoutine = unsafe extern "system" fn(*mut c_void);
type Allocate = unsafe extern "system" fn(usize) -> *mut c_void;
type Construct = unsafe extern "system" fn(*mut c_void, *const [u8; 80]) -> *mut c_void;
type Initialize = unsafe extern "system" fn(*mut c_void);

pub struct LiveGame {
    base: u64,
}

impl LiveGame {
    pub fn attach() -> Result<Self, String> {
        // SAFETY: both are plain queries of ViceHook.
        let (version, base) = unsafe { (sys::getGameVersion(), sys::getGameBase() as u64) };
        if version != GAME_VERSION {
            return Err(format!("game version {version} is not supported"));
        }
        match first_mismatch(read_memory, base) {
            Some(name) => Err(format!("game code differs: {name}")),
            None => Ok(Self { base }),
        }
    }

    pub fn lock_radio(&self) -> RadioLock {
        let object = (self.base + LOCK_OBJECT) as *mut c_void;
        // SAFETY: `attach` checked the code at both addresses, and this is the game's radio lock.
        unsafe {
            let enter: LockRoutine = std::mem::transmute(self.base + LOCK_ENTER);
            let leave: LockRoutine = std::mem::transmute(self.base + LOCK_LEAVE);
            enter(object);
            RadioLock { leave, object }
        }
    }

    /// The tuned station's index and its name hash.
    pub fn tuned_station(&self) -> (i32, u32) {
        let index = AUDIO::GET_PLAYER_RADIO_STATION_INDEX();
        (index, AUDIO::GET_RADIO_STATION_NAME(index) as u32)
    }

    pub fn unlocked_count(&self) -> i32 {
        AUDIO::GET_NUM_UNLOCKED_RADIO_STATIONS()
    }
}

pub struct RadioLock {
    leave: LockRoutine,
    object: *mut c_void,
}

impl Drop for RadioLock {
    fn drop(&mut self) {
        // SAFETY: `lock_radio` entered this lock on this thread.
        unsafe { (self.leave)(self.object) }
    }
}

impl Game for LiveGame {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        read_memory(address, out)
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> bool {
        let mut done = 0;
        // SAFETY: the kernel checks the target range; `bytes` is valid for its length.
        let ok = unsafe {
            WriteProcessMemory(
                GetCurrentProcess(),
                address as *const c_void,
                bytes.as_ptr().cast(),
                bytes.len(),
                &mut done,
            )
        };
        ok != 0 && done == bytes.len()
    }

    fn manager(&self) -> Option<u64> {
        let mut pointer = [0; 8];
        let read = read_memory(self.base + MANAGER_POINTER, &mut pointer);
        Some(u64::from_le_bytes(pointer)).filter(|manager| read && *manager != 0)
    }

    fn tuned_index(&mut self) -> Option<u32> {
        u32::try_from(AUDIO::GET_PLAYER_RADIO_STATION_INDEX()).ok()
    }

    fn build_station(&mut self, descriptor: [u8; 80]) -> Option<u64> {
        let descriptor: &'static [u8; 80] = Box::leak(Box::new(descriptor));
        // SAFETY: `attach` checked the code of all three functions. The game keeps the descriptor's
        // address, so it lives until the process ends.
        unsafe {
            let allocate: Allocate = std::mem::transmute(self.base + STATION_ALLOCATE);
            let construct: Construct = std::mem::transmute(self.base + STATION_CONSTRUCT);
            let initialize: Initialize = std::mem::transmute(self.base + STATION_INITIALIZE);
            let station = allocate(STATION_SIZE);
            if station.is_null() {
                return None;
            }
            construct(station, descriptor);
            initialize(station);
            Some(station as u64)
        }
    }
}

fn read_memory(address: u64, out: &mut [u8]) -> bool {
    let mut done = 0;
    // SAFETY: the kernel checks the source range; `out` is valid for its length.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut done,
        )
    };
    ok != 0 && done == out.len()
}
