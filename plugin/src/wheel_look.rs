// SPDX-License-Identifier: GPL-3.0-or-later
//! What stations and podcasts look like on the radio wheel: their names and pictures.

use crate::now_playing::set_text;
use crate::pictures;
use crate::plugin::log;
use larp_ma_radio::artwork;
use larp_ma_radio::podcast_page::Entry;
use larp_ma_radio::podcasts::Show;
use larp_ma_radio::registry::NewStation;
use larp_ma_radio::station::Station;
use larp_ma_radio::tiles::Tile;
use std::path::Path;

const FIRST_SHOW_LABEL: u32 = 0x4d41_5500;
const FIRST_EPISODE_LABEL: u32 = 0x4d41_6000;

/// Names the stations and says which tiles the wheel's list needs for their pictures.
pub fn prepare(folder: &Path, stations: &[Station], keys: &[NewStation]) -> Vec<Tile> {
    let tile = |(station, key): (&Station, &NewStation)| {
        if !set_text(key.key, &station.name) {
            log(&format!("{}: the name can't be shown", station.name));
        }
        let picture = picture(folder, &station.name, station.cover.as_deref())?;
        Some(Tile { station: key.key, picture })
    };
    stations.iter().zip(keys).filter_map(tile).collect()
}

/// Names the podcasts and their episodes and says what the On demand page needs for them.
pub fn prepare_podcasts(folder: &Path, shows: &[Show]) -> Vec<Entry> {
    let mut episode_labels = FIRST_EPISODE_LABEL..;
    let mut label = |title: &str| {
        let label = episode_labels.next().filter(|label| set_text(*label, title));
        label.unwrap_or_default()
    };
    let entry = |(show, name): (&Show, u32)| {
        if !set_text(name, &show.name) {
            log(&format!("{}: the name can't be shown", show.name));
        }
        let episodes = show.episodes.iter();
        Entry {
            key: show.key,
            name,
            picture: picture(folder, &show.name, show.cover.as_deref()).unwrap_or_default(),
            episodes: episodes.map(|it| (it.track_list, label(&it.title))).collect(),
        }
    };
    shows.iter().zip(FIRST_SHOW_LABEL..).map(entry).collect()
}

/// The key of the player's own picture for this name, or else of the cover, or else of the built-in
/// one.
fn picture(folder: &Path, name: &str, cover: Option<&[u8]>) -> Option<u64> {
    let cover = || Some(("its cover".to_owned(), cover?.to_owned()));
    let best = own_picture(folder, name).or_else(cover);
    let prepared = best.and_then(|(source, file)| {
        let problem = |problem| log(&format!("{name}: {source}: {problem}"));
        artwork::prepare(&file).map_err(problem).ok()
    });
    prepared.or_else(|| artwork::prepare(artwork::DEFAULT).ok()).map(pictures::add)
}

fn own_picture(folder: &Path, name: &str) -> Option<(String, Vec<u8>)> {
    let mut names = artwork::file_names(name).into_iter();
    names.find_map(|name| std::fs::read(folder.join(&name)).ok().map(|file| (name, file)))
}
