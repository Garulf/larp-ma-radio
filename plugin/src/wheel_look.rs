// SPDX-License-Identifier: GPL-3.0-or-later
//! What stations and podcasts look like on the radio wheel: their names and pictures.

use crate::now_playing::set_text;
use crate::pictures;
use crate::plugin::log;
use larp_ma_radio::artwork::Prepared;
use larp_ma_radio::podcast_page::Entry;
use larp_ma_radio::podcasts::Show;
use larp_ma_radio::registry::NewStation;
use larp_ma_radio::station::Station;
use larp_ma_radio::tiles::Tile;

const FIRST_SHOW_LABEL: u32 = 0x4d41_5500;
const FIRST_EPISODE_LABEL: u32 = 0x4d41_6000;

/// Names the stations and says which tiles the wheel's list needs for their pictures.
pub fn prepare(
    stations: &[Station],
    keys: &[NewStation],
    pictures: &mut impl Iterator<Item = Prepared>,
) -> Vec<Tile> {
    let tile = |(station, key): (&Station, &NewStation)| {
        if !set_text(key.key, &station.name) {
            log(&format!("{}: the name can't be shown", station.name));
        }
        let picture = picture(&station.name, pictures.next()?)?;
        Some(Tile { station: key.key, picture })
    };
    stations.iter().zip(keys).filter_map(tile).collect()
}

/// Names the podcasts and their episodes and says what the On demand page needs for them.
pub fn prepare_podcasts(
    shows: &[Show],
    pictures: &mut impl Iterator<Item = Prepared>,
) -> Vec<Entry> {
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
            picture: pictures.next().and_then(|p| picture(&show.name, p)).unwrap_or_default(),
            episodes: episodes.map(|it| (it.track_list, label(&it.title))).collect(),
        }
    };
    shows.iter().zip(FIRST_SHOW_LABEL..).map(entry).collect()
}

fn picture(name: &str, prepared: Prepared) -> Option<u64> {
    if let Some(problem) = prepared.problem {
        log(&format!("{name}: {problem}"));
    }
    prepared.pixels.map(pictures::add)
}
