// SPDX-License-Identifier: GPL-3.0-or-later
//! A station of ours: something that Music Assistant plays on the game's speaker.

use crate::jukebox::Media;
use crate::music_assistant::{Playlist, Server};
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
    Podcasts(Arc<Tape>),
}

/// The chosen playlists of the server as stations, or its favorites if none is chosen.
pub fn playlist_stations(server: &Server, chosen: &[String]) -> Result<Vec<Station>, String> {
    let mut playlists = server.playlists(chosen)?;
    playlists.truncate(MAX_STATIONS);
    let mut stations = Vec::with_capacity(playlists.len());
    for some in playlists.chunks(COVERS_AT_ONCE) {
        let covers: Vec<_> = std::thread::scope(|scope| {
            let ask = |playlist| scope.spawn(move || server.cover(playlist));
            let threads: Vec<_> = some.iter().map(ask).collect();
            threads.into_iter().map(|thread| thread.join().ok().flatten()).collect()
        });
        let station = |(playlist, cover): (&Playlist, _)| Station {
            cover,
            ..Station::playlist(&playlist.name, &playlist.uri)
        };
        stations.extend(some.iter().zip(covers).map(station));
    }
    Ok(stations)
}

/// The chosen playlists that none of the stations plays.
pub fn left_out<'a>(chosen: &'a [String], stations: &[Station]) -> Vec<&'a String> {
    let is_on = |uri: &&String| {
        let plays =
            |station: &Station| matches!(&station.source, Source::Playlist(on) if on == *uri);
        stations.iter().any(plays)
    };
    chosen.iter().filter(|uri| !is_on(uri)).collect()
}

impl Station {
    pub fn playlist(name: &str, uri: &str) -> Self {
        Self { name: name.to_owned(), cover: None, source: Source::Playlist(uri.to_owned()) }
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
            Source::Podcasts(tape) => tape.order().map(Media::Episode),
        }
    }
}
