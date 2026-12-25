// SPDX-License-Identifier: GPL-3.0-or-later
//! A station of ours: something that Music Assistant plays on the game's speaker.

use crate::jukebox::Media;
use crate::music_assistant::{Playlist, Server};
use crate::tape::Tape;
use std::sync::Arc;

pub const MAX_STATIONS: usize = 16;

pub struct Station {
    pub name: String,
    pub cover: Option<Vec<u8>>,
    source: Source,
}

enum Source {
    /// Whatever plays on the speaker.
    Speaker,
    Playlist(String),
    Podcasts(Arc<Tape>),
}

/// The server's playlists as stations.
pub fn playlist_stations(server: &Server) -> Result<Vec<Station>, String> {
    let playlists = server.playlists()?;
    let with_cover = |playlist: Playlist| {
        let cover = server.cover(&playlist);
        Station { name: playlist.name, cover, source: Source::Playlist(playlist.uri) }
    };
    Ok(playlists.into_iter().take(MAX_STATIONS - 1).map(with_cover).collect())
}

impl Station {
    /// The station of the speaker itself.
    pub fn speaker() -> Self {
        Self { name: "Radio".to_owned(), cover: None, source: Source::Speaker }
    }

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
            Source::Speaker => Some(Media::Anything),
            Source::Playlist(uri) => Some(Media::Playlist(uri.clone())),
            Source::Podcasts(tape) => tape.order().map(Media::Episode),
        }
    }
}
