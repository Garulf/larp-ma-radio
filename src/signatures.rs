// SPDX-License-Identifier: GPL-3.0-or-later
//! The game code this mod calls or relies on, build 1.0.2.1, as LARP-SpotifyRadio identified it.

pub const GAME_VERSION: u32 = 1_794_606_036;

pub const MANAGER_POINTER: u64 = 0xab5_cdf8;
pub const LOCK_OBJECT: u64 = 0xaad_44e0;
pub const LOCK_ENTER: u64 = 0x4b40;
pub const LOCK_LEAVE: u64 = 0x4d9_dab0;
pub const STATION_ALLOCATE: u64 = 0x4f9_7130;
pub const STATION_CONSTRUCT: u64 = 0x198_4410;
pub const STATION_INITIALIZE: u64 = 0x242_ecb0;
const STATION_APPEND: u64 = 0x198_43c9;
const UNLOCKED_QUERY: u64 = 0x4c0_8390;
const STATION_LOOKUP: u64 = 0x533_5960;

const SIGNATURES: [(&str, u64, &[u8]); 8] = [
    (
        "lock enter",
        LOCK_ENTER,
        &[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x69,
            0x1c, 0x48,
        ],
    ),
    (
        "lock leave",
        LOCK_LEAVE,
        &[0x48, 0x8b, 0x01, 0xff, 0x49, 0x10, 0x75, 0x2a, 0x49, 0xb8, 0, 0, 0, 0, 0xff, 0xff],
    ),
    ("station allocate", STATION_ALLOCATE, &[0xba, 0x10, 0, 0, 0, 0xe9, 0x36, 0x50, 0xe0, 0xff]),
    (
        "station construct",
        STATION_CONSTRUCT,
        &[
            0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x29, 0x74, 0x24,
            0x20, 0x48, 0x89, 0xd7, 0x48, 0x89, 0xce, 0xe8,
        ],
    ),
    (
        "station initialize",
        STATION_INITIALIZE,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x80, 0,
            0, 0, 0xc5, 0xf9, 0x7f, 0x7c, 0x24, 0x70, 0xc5,
        ],
    ),
    (
        "station append",
        STATION_APPEND,
        &[
            0x48, 0x63, 0x87, 0x40, 0x08, 0, 0, 0x8d, 0x48, 0x01, 0x89, 0x8f, 0x40, 0x08, 0, 0,
            0x4c, 0x89, 0x64, 0xc7, 0x40,
        ],
    ),
    (
        "unlocked query",
        UNLOCKED_QUERY,
        &[0x48, 0x8b, 0x05, 0x61, 0x4a, 0xf5, 0x05, 0x8b, 0x80, 0x64, 0x09, 0, 0, 0xc3],
    ),
    (
        "station lookup",
        STATION_LOOKUP,
        &[
            0x39, 0x91, 0x40, 0x08, 0, 0, 0x76, 0x08, 0x89, 0xd0, 0x48, 0x8b, 0x44, 0xc1, 0x40,
            0xc3, 0x31, 0xc0, 0xc3,
        ],
    ),
];

/// The first piece of game code that is not what this mod expects.
pub fn first_mismatch(read: impl Fn(u64, &mut [u8]) -> bool, base: u64) -> Option<&'static str> {
    SIGNATURES
        .iter()
        .find(|(_, at, expected)| {
            let mut actual = vec![0; expected.len()];
            !read(base + at, &mut actual) || actual != *expected
        })
        .map(|(name, ..)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1_4000_0000;

    fn game_code(changed: Option<(usize, usize)>) -> impl Fn(u64, &mut [u8]) -> bool {
        move |address, out| {
            let found = SIGNATURES.iter().position(|(_, at, _)| BASE + at == address);
            let Some(index) = found else { return false };
            out.copy_from_slice(SIGNATURES[index].2);
            if let Some((which, byte)) = changed
                && which == index
            {
                out[byte] ^= 1;
            }
            true
        }
    }

    #[test]
    fn the_known_build_matches() {
        assert_eq!(first_mismatch(game_code(None), BASE), None);
    }

    #[test]
    fn signature_check_rejects_one_changed_byte() {
        for (index, (name, _, bytes)) in SIGNATURES.iter().enumerate() {
            for byte in 0..bytes.len() {
                let mismatch = first_mismatch(game_code(Some((index, byte))), BASE);
                assert_eq!(mismatch, Some(*name), "byte {byte}");
            }
        }
    }

    #[test]
    fn unreadable_code_is_a_mismatch() {
        assert_eq!(first_mismatch(|_, _| false, BASE), Some("lock enter"));
    }
}
