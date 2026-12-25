// SPDX-License-Identifier: GPL-3.0-or-later
//! A station of ours: a stream, or a playlist or podcast that a shared stream plays when asked.

use crate::config::StationConfig;
use crate::http::StreamUrl;
use crate::music_assistant::{Jukebox, Playlist, Server};
use crate::station_stream::SharedBuffer;
use crate::tape::Tape;
use std::sync::Arc;
use std::time::Duration;

/// A jump is often followed by another, and the game makes one of its own after starting an episode.
const JUMPS_SETTLE: Duration = Duration::from_millis(300);

#[derive(Clone)]
pub struct Station {
    pub name: String,
    pub url: StreamUrl,
    pub cover: Option<Vec<u8>>,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Stream,
    Playlist(Arc<Jukebox>, String),
    Podcasts(Arc<Jukebox>, Arc<Tape>),
}

/// What a station's stream was made to play.
pub struct Prepared(Option<(Arc<Tape>, u32, f32)>);

impl From<StationConfig> for Station {
    fn from(StationConfig { name, url }: StationConfig) -> Self {
        Self { name, url, cover: None, source: Source::Stream }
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

/// The station that plays the server's favorite podcasts.
pub fn podcast_station(server: Server, broadcast: StreamUrl) -> Result<Station, String> {
    let shows = server.podcasts()?;
    if shows.is_empty() {
        return Err("Music Assistant has no favorite podcast with episodes".to_owned());
    }
    Ok(Station::podcasts(Jukebox::new(server, broadcast), Arc::new(Tape::new(shows))))
}

impl Station {
    pub fn from_playlist(
        playlist: Playlist,
        cover: Option<Vec<u8>>,
        jukebox: &Arc<Jukebox>,
    ) -> Self {
        let url = jukebox.station().clone();
        let source = Source::Playlist(Arc::clone(jukebox), playlist.uri);
        Self { name: playlist.name, url, cover, source }
    }

    /// The station that plays what is on the tape.
    pub fn podcasts(jukebox: Jukebox, tape: Arc<Tape>) -> Self {
        let url = jukebox.station().clone();
        let source = Source::Podcasts(Arc::new(jukebox), tape);
        Self { name: "Podcasts".to_owned(), url, cover: None, source }
    }

    /// The tape, if this station plays one.
    pub fn tape(&self) -> Option<&Arc<Tape>> {
        match &self.source {
            Source::Podcasts(_, tape) => Some(tape),
            _ => None,
        }
    }

    /// Whether only one of the two can be on at a time.
    pub fn excludes(&self, other: &Self) -> bool {
        match (&self.source, &other.source) {
            (Source::Playlist(ours, uri), Source::Playlist(theirs, other)) => {
                Arc::ptr_eq(ours, theirs) && uri != other
            }
            _ => false,
        }
    }

    /// Makes the stream play this station, if it plays others too.
    pub fn prepare(&self, wanted: impl Fn() -> bool) -> Result<Prepared, String> {
        match &self.source {
            Source::Stream => Ok(Prepared(None)),
            Source::Playlist(jukebox, uri) => jukebox.put_on(uri, wanted).map(|()| Prepared(None)),
            Source::Podcasts(jukebox, tape) => loop {
                let order = tape.order().ok_or("no episode is chosen")?;
                std::thread::sleep(JUMPS_SETTLE);
                if tape.is_current(order.turn) {
                    let from = jukebox.put_on_episode(&order.uri, order.from)?;
                    return Ok(Prepared(Some((Arc::clone(tape), order.turn, from))));
                }
            },
        }
    }
}

impl Prepared {
    /// Whether the station has not been told to play something else since.
    pub fn is_current(&self) -> bool {
        self.0.as_ref().is_none_or(|(tape, turn, _)| tape.is_current(*turn))
    }

    /// The first sound goes into the buffer.
    pub fn started(&self, buffer: &SharedBuffer) {
        if let Some((tape, turn, from)) = &self.0 {
            tape.started(*turn, *from, SharedBuffer::clone(buffer));
        }
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some((tape, turn, _)) = &self.0 {
            tape.stopped(*turn);
        }
    }
}
