// SPDX-License-Identifier: GPL-3.0-or-later
//! A station of ours: something that Music Assistant plays on the game's speaker.

use crate::jukebox::Media;
use crate::music_assistant::{LibraryItem, RADIO, Server};
use crate::tape::Tape;
use std::sync::Arc;

pub const MAX_STATIONS: usize = 32;
const COVERS_AT_ONCE: usize = 6;

pub struct Station {
    pub name: String,
    pub cover: Option<Vec<u8>>,
    source: Source,
}

enum Source {
    Playlist(String),
    Radio(String),
    Podcasts(Arc<Tape>),
}

/// The chosen playlists and radio stations of the server, or its favorite playlists if none is
/// chosen.
pub fn library_stations(server: &Server, chosen: &[String]) -> Result<Vec<Station>, String> {
    let mut lineup = server.lineup(chosen)?;
    lineup.truncate(MAX_STATIONS);
    let mut stations = Vec::with_capacity(lineup.len());
    for some in lineup.chunks(COVERS_AT_ONCE) {
        let covers: Vec<_> = std::thread::scope(|scope| {
            let ask = |item| scope.spawn(move || server.cover(item));
            let threads: Vec<_> = some.iter().map(ask).collect();
            threads.into_iter().map(|thread| thread.join().ok().flatten()).collect()
        });
        let station =
            |(item, cover): (&LibraryItem, _)| Station { cover, ..Station::from_library(item) };
        stations.extend(some.iter().zip(covers).map(station));
    }
    Ok(stations)
}

/// The chosen playlists and radio stations that none of the stations plays.
pub fn left_out<'a>(chosen: &'a [String], stations: &[Station]) -> Vec<&'a String> {
    let is_on = |uri: &&String| {
        let plays = |station: &Station| match &station.source {
            Source::Playlist(on) | Source::Radio(on) => on == *uri,
            Source::Podcasts(_) => false,
        };
        stations.iter().any(plays)
    };
    chosen.iter().filter(|uri| !is_on(uri)).collect()
}

impl Station {
    fn from_library(item: &LibraryItem) -> Self {
        let kind = if item.uri.starts_with(RADIO) { Self::radio } else { Self::playlist };
        kind(&item.name, &item.uri)
    }

    pub fn playlist(name: &str, uri: &str) -> Self {
        Self { name: name.to_owned(), cover: None, source: Source::Playlist(uri.to_owned()) }
    }

    pub fn radio(name: &str, uri: &str) -> Self {
        Self { name: name.to_owned(), cover: None, source: Source::Radio(uri.to_owned()) }
    }

    /// The station that plays what is on the tape.
    pub fn podcasts(tape: Arc<Tape>) -> Self {
        Self { name: "Podcasts".to_owned(), cover: None, source: Source::Podcasts(tape) }
    }

    /// The tape, if this station plays one.
    pub fn tape(&self) -> Option<&Arc<Tape>> {
        match &self.source {
            Source::Podcasts(tape) => Some(tape),
            _ => None,
        }
    }

    /// What it plays now, if anything is chosen.
    pub fn media(&self) -> Option<Media> {
        match &self.source {
            Source::Playlist(uri) => Some(Media::Playlist(uri.clone())),
            Source::Radio(uri) => Some(Media::Radio(uri.clone())),
            Source::Podcasts(tape) => tape.order().map(Media::Episode),
        }
    }
}
