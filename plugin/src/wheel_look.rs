// SPDX-License-Identifier: GPL-3.0-or-later
//! What stations and podcasts look like on the radio wheel: their names and pictures.

use crate::now_playing::set_text;
use crate::plugin::log;
use larp_ma_radio::artwork::{self, Slot};
use larp_ma_radio::podcast_page::Entry;
use larp_ma_radio::podcasts::Show;
use larp_ma_radio::registry::NewStation;
use larp_ma_radio::station::Station;
use larp_ma_radio::tiles::Tile;
use std::path::Path;
use vicehook::sys;

const FIRST_SHOW_LABEL: u32 = 0x4d41_5500;
const FIRST_EPISODE_LABEL: u32 = 0x4d41_6000;

/// Hands the names and pictures to ViceHook, and says which tiles the wheel's list needs for them.
/// Call it before the game reads the pictures, which it does once.
pub fn prepare(folder: &Path, stations: &[Station], keys: &[NewStation]) -> Vec<Tile> {
    for (station, key) in stations.iter().zip(keys) {
        if !set_text(key.key, &station.name) {
            log(&format!("{}: the name can't be shown", station.name));
        }
    }
    let slots = artwork::SLOTS.iter();
    if stations.len() > slots.len() {
        log(&format!("only the first {} stations get a picture", slots.len()));
    }
    let with_slots = stations.iter().zip(keys).zip(slots);
    with_slots
        .filter_map(|((station, key), slot)| {
            set_picture(folder, &station.name, station.cover.as_deref(), slot)
                .then_some(Tile { station: key.key, picture: slot.picture })
        })
        .collect()
}

/// Hands the podcasts' names, titles and pictures to ViceHook, and says what the On demand page
/// needs for them. As with stations, call it before the game reads the pictures.
pub fn prepare_podcasts(folder: &Path, shows: &[Show]) -> Vec<Entry> {
    let mut episode_labels = FIRST_EPISODE_LABEL..;
    let mut label = |title: &str| {
        let label = episode_labels.next().filter(|label| set_text(*label, title));
        label.unwrap_or_default()
    };
    let numbered = shows.iter().zip(&artwork::SHOW_SLOTS).zip(FIRST_SHOW_LABEL..);
    numbered
        .map(|((show, slot), name)| {
            let shown = set_text(name, &show.name)
                && set_picture(folder, &show.name, show.cover.as_deref(), slot);
            if !shown {
                log(&format!("{}: its name or picture can't be shown", show.name));
            }
            let episodes = show.episodes.iter();
            Entry {
                key: show.key,
                name,
                picture: slot.picture,
                episodes: episodes.map(|it| (it.track_list, label(&it.title))).collect(),
            }
        })
        .collect()
}

/// Uses the player's own picture for this name, or else the cover, or else the built-in one.
fn set_picture(folder: &Path, name: &str, cover: Option<&[u8]>, slot: &Slot) -> bool {
    let result = try_picture(folder, name, cover, slot);
    if let Err(problem) = &result {
        log(&format!("{name}: no picture: {problem}"));
    }
    result.is_ok()
}

fn try_picture(folder: &Path, name: &str, cover: Option<&[u8]>, slot: &Slot) -> Result<(), String> {
    let cover = || Some(("its cover".to_owned(), cover?.to_owned()));
    let picture = own_picture(folder, name).or_else(cover).map_or_else(
        || artwork::prepare(artwork::DEFAULT),
        |(source, file)| {
            artwork::prepare(&file).or_else(|problem| {
                log(&format!("{name}: {source}: {problem}; the built-in picture is used"));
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

fn own_picture(folder: &Path, name: &str) -> Option<(String, Vec<u8>)> {
    let mut names = artwork::file_names(name).into_iter();
    names.find_map(|name| std::fs::read(folder.join(&name)).ok().map(|file| (name, file)))
}
