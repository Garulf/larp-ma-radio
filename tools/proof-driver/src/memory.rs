// SPDX-License-Identifier: GPL-3.0-or-later
//! Searches the memory the game writes to, on a thread of its own so that the game goes on.

use crate::log;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const PIECE: usize = 1 << 24;
const MOST_SHOWN: usize = 60;

/// `what` is a text in quotes, or hexadecimal: 8 digits for a hash and 16 for an address.
pub fn find(what: &str) {
    let Some(needle) = needle(what) else { return log("nothing to find") };
    let what = what.to_owned();
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let mut found = Vec::new();
        let mut searched = 0;
        let mut piece = vec![0; PIECE];
        for (address, size) in written_regions() {
            searched += size;
            for at in (address..address + size).step_by(PIECE - needle.len()) {
                let length = PIECE.min(address + size - at);
                found.extend(
                    memchr::memmem::find_iter(read(at, &mut piece[..length]), &needle)
                        .map(|offset| at + offset),
                );
            }
        }
        let (count, seconds) = (found.len(), start.elapsed().as_secs_f32());
        log(&format!("found {what} {count} times in {} MB, {seconds:.1} s", searched >> 20));
        for place in found.iter().take(MOST_SHOWN) {
            log(&format!("{what} is at {place:#x}"));
        }
    });
}

fn needle(what: &str) -> Option<Vec<u8>> {
    if let Some(text) = what.strip_prefix('"') {
        return Some(text.trim_end_matches('"').as_bytes().to_vec())
            .filter(|text| !text.is_empty());
    }
    match what.len() {
        8 => Some(u32::from_str_radix(what, 16).ok()?.to_le_bytes().to_vec()),
        16 => Some(u64::from_str_radix(what, 16).ok()?.to_le_bytes().to_vec()),
        _ => None,
    }
}

fn read(address: usize, into: &mut [u8]) -> &[u8] {
    let mut length = 0;
    // SAFETY: the call checks the source range itself, and `into` is writable for its length.
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            into.as_mut_ptr().cast(),
            into.len(),
            &mut length,
        );
    }
    &into[..length]
}

fn written_regions() -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    let mut address = 0;
    loop {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: the call only fills in `region`.
        let known = unsafe {
            VirtualQuery(address as *const _, &mut region, size_of::<MEMORY_BASIC_INFORMATION>())
        };
        if known == 0 {
            return regions;
        }
        let start = region.BaseAddress as usize;
        if region.State == MEM_COMMIT && region.Protect == PAGE_READWRITE {
            regions.push((start, region.RegionSize));
        }
        address = start + region.RegionSize;
    }
}
