// SPDX-License-Identifier: GPL-3.0-or-later
//! A station on the wheel: a stream, or a playlist that a shared stream plays when asked.

use crate::config::StationConfig;
use crate::http::StreamUrl;
use crate::music_assistant::{Jukebox, Playlist, Server};
use std::sync::Arc;

#[derive(Clone)]
pub struct Station {
    pub name: String,
    pub url: StreamUrl,
    pub cover: Option<Vec<u8>>,
    playlist: Option<(Arc<Jukebox>, String)>,
}

impl From<StationConfig> for Station {
    fn from(StationConfig { name, url }: StationConfig) -> Self {
        Self { name, url, cover: None, playlist: None }
    }
}

/// The server's playlists as stations. Each is played by the next of `broadcasts`, so that
/// neighbors on the wheel don't share one. Only the first `covers` get a picture.
pub fn playlist_stations(
    server: &Server,
    broadcasts: &[StreamUrl],
    covers: usize,
) -> Result<Vec<Station>, String> {
    let jukeboxes: Vec<_> = broadcasts
        .iter()
        .map(|station| Arc::new(Jukebox::new(server.clone(), station.clone())))
        .collect();
    let playlists = server.playlists()?.into_iter().zip(jukeboxes.iter().cycle()).enumerate();
    Ok(playlists
        .map(|(index, (playlist, jukebox))| {
            let cover = if index < covers { server.cover(&playlist) } else { None };
            Station::from_playlist(playlist, cover, jukebox)
        })
        .collect())
}

impl Station {
    pub fn from_playlist(
        playlist: Playlist,
        cover: Option<Vec<u8>>,
        jukebox: &Arc<Jukebox>,
    ) -> Self {
        let url = jukebox.station().clone();
        let source = (Arc::clone(jukebox), playlist.uri);
        Self { name: playlist.name, url, cover, playlist: Some(source) }
    }

    /// Whether only one of the two can be on at a time.
    pub fn excludes(&self, other: &Self) -> bool {
        match (&self.playlist, &other.playlist) {
            (Some((ours, uri)), Some((theirs, other))) => Arc::ptr_eq(ours, theirs) && uri != other,
            _ => false,
        }
    }

    /// Makes the stream play this station, if it plays others too.
    pub fn prepare(&self, wanted: impl Fn() -> bool) -> Result<(), String> {
        match &self.playlist {
            Some((jukebox, uri)) => jukebox.put_on(uri, wanted),
            None => Ok(()),
        }
    }
}
