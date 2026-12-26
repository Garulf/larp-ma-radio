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
pub const ENTITY_FROM_HANDLE: u64 = 0x35_0170;
pub const RECEIVER_OF_ENTITY: u64 = 0x1be_5130;
/// The station key, the volume and the switch of whatever a handle names: the player's headphones,
/// a car or an object with a radio. The game's scripts ask these under the radio lock.
pub const RADIO_STATION_OF: u64 = 0x4c0_8790;
pub const RADIO_VOLUME_OF: u64 = 0x4c0_8830;
pub const RADIO_IS_ON: u64 = 0x58c_bd30;
pub const CAR_RADIO_CAN_PLAY: u64 = 0x512_35f0;
pub const CAMERA_FRAME: u64 = 0x520_bd90;
pub const APP_MANAGER_POINTER: u64 = 0x999_abd8;
pub const APP_STATE_GETTER: u64 = 0x4df_8430;
pub const RADIO_VOLUME: u64 = 0x9f1_5e98;
pub const MASTER_VOLUME: u64 = 0x9f1_5eac;
/// Where the scripts' memory is, and its size.
pub const ALL_OBJECTS: u64 = 0xabc_e1e8;
pub const ALL_OBJECTS_SIZE: u64 = 0x100_0000;
/// A function of the game's and the code it starts with.
#[derive(Clone, Copy)]
pub struct Function {
    pub place: u64,
    pub start: [u8; 16],
}

impl Function {
    /// Whether the running game has this function.
    pub fn is_there(&self, read: impl Fn(u64, &mut [u8]) -> bool, base: u64) -> bool {
        let mut actual = [0; 16];
        read(base + self.place, &mut actual) && actual == self.start
    }
}

const fn function(place: u64, start: u128) -> Function {
    Function { place, start: start.to_be_bytes() }
}

/// Gives a script or menu one of the interface's pictures by its key.
pub const STORE_PICTURE: Function = function(0x403_7a10, 0x41565657534883ec584889cf4c89c14d);
/// Says whether the picture that a part of the interface waits for is loaded. Until then it is not
/// asked for.
pub const PICTURE_LOADED: Function = function(0x13b_8a20, 0x41574156415541545657534883ec304c);
/// Gives the width and height of one of the interface's pictures by its key.
pub const PICTURE_SIZE: Function = function(0x15b_e960, 0x564883ec2048c701000000004885d274);
/// Makes such a picture from a texture.
pub const PICTURE_FROM_TEXTURE: Function = function(0x403_6f20, 0x415741564154565755534883ec60c5f8);
/// Gives the memory for the pixels of a downloaded picture.
pub const PIXEL_MEMORY: Function = function(0x196_2d10, 0x4157415641554154565755534883ec48);
pub const CREATE_TEXTURE: Function = function(0x520_4e60, 0xe94b7014fbcccccccccccccccccccccc);

/// These are checked as they are used, since the stations play without them. First the song and the
/// artist under a station's name.
pub const SONG_QUERY: Function = function(0x4c0_bbd0, 0x5648_83ec_5048_8b01_488b_4908_4889_4424);
pub const ARTIST_QUERY: Function = function(0x4c0_bd00, 0x5648_83ec_5048_8b01_488b_4908_4889_4424);
/// What the wheel's script asks for its tiles: how many stations there are, each one's key and, by
/// key, the name and picture. Then the station a radio is on and tuning it, both called by scripts.
pub const STATION_COUNT: Function = function(0x4bf_4630, 0x5657_4883_ec28_8379_1000_4889_ce78_2b48);
pub const STATION_KEY: Function = function(0x4bf_4a40, 0x5657_5348_83ec_3083_7910_0048_89ce_7843);
pub const STATION_LOOK: Function = function(0x4bf_49f0, 0x5657_4883_ec28_8379_1000_4889_ce78_2b48);
pub const TUNED_TO: Function = function(0x4bf_40d0, 0x5657_5348_83ec_4083_7910_0048_89ce_784e);
pub const TUNE: Function = function(0x4bf_8a80, 0x5657_4883_ec38_8379_1000_4889_ce78_3f48);
/// Called by scripts to tell the page that a field of its data has changed.
pub const FIELD_CHANGED: Function = function(0x44c_c950, 0x5657_4883_ec28_8379_1000_4889_ce78_2b48);
/// The data of the page with the wheel.
pub const WHEEL_PAGE: u64 = 0xaae9_639c;
/// The rest is for podcasts.
/// The first two are the game's side of its scripts: making an object and finding a method.
pub const NEW_OBJECT: Function = function(0x7c_d470, 0x5657_5348_83ec_3048_8d5c_2428_4889_ce48);
pub const FIND_METHOD: Function = function(0x53f_3510, 0x4157_4156_4154_5657_5553_4883_ec20_4c8b);
pub const NEW_ARRAY: Function = function(0x51a_42f0, 0x4156_5657_5348_83ec_488b_416c_89d6_4889);
/// Takes the next free piece of the scripts' memory, whose free blocks `podcast_page` measures.
pub const TAKE_MEMORY: Function = function(0x4f6_7510, 0x4157_4156_4155_4154_5657_5348_83ec_308b);
/// The rest are called by the scripts themselves, each with a pointer to a `Call`.
pub const PLAY_EPISODE: Function = function(0x4bf_0ed0, 0x5657_4883_ec28_8379_1000_4889_ce78_3a48);
pub const IS_MISSING: Function = function(0x4bf_66f0, 0x5657_4883_ec28_8379_1000_4889_ce78_3448);
pub const CURRENT_TRACK: Function = function(0x4bf_3d20, 0x5657_5348_83ec_3083_7910_0048_89ce_7843);
pub const TRACK_LENGTH: Function = function(0x4bf_3cc0, 0x5657_4883_ec28_8379_1000_4889_ce78_3a48);
pub const TRACK_POSITION: Function =
    function(0x4bf_3df0, 0x5657_4883_ec28_8379_1000_4889_ce78_3a48);
pub const GO_TO: Function = function(0x4bf_97b0, 0x5657_4883_ec28_8379_1000_4889_ce78_3648);
pub const SKIP_BY: Function = function(0x4bf_9850, 0x5657_4883_ec28_8379_1000_4889_ce78_3648);
const STATION_APPEND: u64 = 0x198_43c9;
const UNLOCKED_QUERY: u64 = 0x4c0_8390;
const STATION_LOOKUP: u64 = 0x533_5960;

const SIGNATURES: [(&str, u64, &[u8]); 26] = [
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
    (
        "entity from handle",
        ENTITY_FROM_HANDLE,
        &[0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x56, 0x71, 0x0e, 0x00],
    ),
    (
        "receiver of entity",
        RECEIVER_OF_ENTITY,
        &[0x0f, 0xb6, 0x41, 0x30, 0x49, 0x89, 0xc8, 0x83, 0xf8, 0x02, 0x75, 0x08],
    ),
    (
        "radio station of",
        RADIO_STATION_OF,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x58, 0x48, 0x89, 0xce, 0x48, 0x8b, 0x02, 0x48, 0x8b,
            0x4a, 0x08,
        ],
    ),
    (
        "radio volume of",
        RADIO_VOLUME_OF,
        &[
            0x56, 0x48, 0x83, 0xec, 0x50, 0x48, 0x8b, 0x01, 0x48, 0x8b, 0x49, 0x08, 0x48, 0x89,
            0x44, 0x24,
        ],
    ),
    (
        "radio is on",
        RADIO_IS_ON,
        &[
            0x56, 0x53, 0x48, 0x83, 0xec, 0x58, 0x48, 0x8b, 0x01, 0x48, 0x8b, 0x49, 0x08, 0x48,
            0x89, 0x44,
        ],
    ),
    ("receiver power", 0x4c0_83d2, &[0x8a, 0x80, 0xd7, 0x03, 0, 0]),
    ("receiver station", 0x4c0_87fe, &[0x48, 0x8b, 0x80, 0xc0, 0x01, 0, 0, 0x48, 0x85, 0xc0]),
    ("car radio query", 0x5_5580, &[0xe8, 0x6b, 0xe0, 0x0c, 0x05, 0x84, 0xc0, 0x74, 0x38]),
    (
        "car radio can play",
        CAR_RADIO_CAN_PLAY,
        &[0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x85, 0xc9, 0x74, 0x3f],
    ),
    (
        "car radio power",
        0x512_3651,
        &[0x8b, 0x80, 0x00, 0x02, 0x00, 0x00, 0x85, 0xc0, 0x0f, 0x45, 0xf8],
    ),
    (
        "camera frame",
        CAMERA_FRAME,
        &[
            0xc5, 0xf9, 0x6f, 0x15, 0xd8, 0x11, 0xe2, 0x04, 0xc5, 0xfc, 0x10, 0x05, 0xb0, 0x11,
            0xe2, 0x04, 0xc5, 0xfc, 0x10, 0x1d, 0x98, 0x11, 0xe2, 0x04,
        ],
    ),
    (
        "volume scaling",
        0x53a_58c0,
        &[
            0x89, 0xc8, 0x48, 0x8d, 0x15, 0xcb, 0x05, 0xb7, 0x04, 0x8b, 0x04, 0x82, 0xc4, 0xe1,
            0xfa, 0x2a, 0xc0, 0xc5, 0xfa, 0x59, 0x05, 0x07, 0x61, 0xdb, 0x00, 0x8b, 0x05, 0xcd,
            0x05, 0xb7, 0x04, 0xc4, 0xe1, 0xf2, 0x2a, 0xc8, 0xc5, 0xfa, 0x59, 0xc1, 0xc3,
        ],
    ),
    (
        "volume settings",
        0x57f_9a25,
        &[
            0x8b, 0x42, 0x34, 0x48, 0x89, 0xd6, 0x89, 0x05, 0x63, 0xc4, 0x71, 0x04, 0xc4, 0xe3,
            0x79, 0x04, 0x42, 0x38, 0x27, 0xc5, 0xf8, 0x11, 0x05, 0x58, 0xc4, 0x71, 0x04, 0x8b,
            0x42, 0x30, 0x89, 0x05, 0x63, 0xc4, 0x71, 0x04,
        ],
    ),
    ("app lookup", 0x6_e640, &[0x56, 0x66, 0x85, 0xd2, 0x74, 0x57, 0x0f, 0xb7, 0xd2]),
    ("app manager", 0x4ec_8b50, &[0x48, 0x8b, 0x05, 0x81, 0x20, 0xad, 0x04, 0xc3]),
    ("app state", APP_STATE_GETTER, &[0x48, 0x8d, 0x41, 0x18, 0xc3]),
    (
        "map query",
        0x119_a790,
        &[0x0f, 0xb7, 0x50, 0x28, 0x48, 0x8b, 0x48, 0x20, 0x41, 0xb8, 0x88, 0xb4, 0x46, 0x86],
    ),
    (
        "pause query",
        0x119_a7b6,
        &[0x0f, 0xb7, 0x50, 0x28, 0x48, 0x8b, 0x48, 0x20, 0x41, 0xb8, 0xd2, 0x6a, 0xc4, 0x01],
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
