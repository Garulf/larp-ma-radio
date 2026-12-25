// SPDX-License-Identifier: GPL-3.0-or-later
//! What a station looks like on the radio wheel: its name and its picture.

use crate::plugin::log;
use larp_ma_radio::artwork::{self, Slot};
use larp_ma_radio::config::StationConfig;
use larp_ma_radio::registry::NewStation;
use larp_ma_radio::tiles::Tile;
use std::ffi::CString;
use std::path::Path;
use vicehook::sys;

/// Hands the names and pictures to ViceHook, and says which tiles the wheel's list needs for them.
/// Call it before the game reads the pictures, which it does once.
pub fn prepare(folder: &Path, stations: &[StationConfig], keys: &[NewStation]) -> Vec<Tile> {
    for (station, key) in stations.iter().zip(keys) {
        if !set_name(key.key, &station.name) {
            log(&format!("{}: the name can't be shown", station.name));
        }
    }
    let slots = artwork::SLOTS.iter();
    if stations.len() > slots.len() {
        log(&format!("only the first {} stations get a picture", slots.len()));
    }
    let with_slots = stations.iter().zip(keys).zip(slots);
    with_slots
        .filter_map(|((station, key), slot)| match set_picture(folder, station, slot) {
            Ok(()) => Some(Tile { station: key.key, picture: slot.picture }),
            Err(problem) => {
                log(&format!("{}: no picture: {problem}", station.name));
                None
            }
        })
        .collect()
}

fn set_name(label: u32, name: &str) -> bool {
    let Ok(text) = CString::new(name) else { return false };
    // SAFETY: ViceHook copies the text, which ends in a zero.
    unsafe { sys::textLabelSet(label, text.as_ptr()) != 0 }
}

fn set_picture(folder: &Path, station: &StationConfig, slot: &Slot) -> Result<(), String> {
    let picture = own_picture(folder, &station.name).map_or_else(
        || artwork::prepare(artwork::DEFAULT),
        |(name, file)| {
            artwork::prepare(&file).or_else(|problem| {
                log(&format!("{name}: {problem}; the built-in picture is used"));
                artwork::prepare(artwork::DEFAULT)
            })
        },
    )?;
    // SAFETY: ViceHook copies the bytes, whose number is passed with them.
    let swap = unsafe {
        sys::textureSwapAdd(
            artwork::STORE.as_ptr(),
            slot.file_offset,
            slot.stored_size,
            picture.len() as u32,
            picture.as_ptr().cast(),
        )
    };
    (swap != 0).then_some(()).ok_or_else(|| "ViceHook refused it".to_owned())
}

fn own_picture(folder: &Path, station: &str) -> Option<(String, Vec<u8>)> {
    let mut names = artwork::file_names(station).into_iter();
    names.find_map(|name| std::fs::read(folder.join(&name)).ok().map(|file| (name, file)))
}
