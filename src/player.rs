// SPDX-License-Identifier: GPL-3.0-or-later
//! Follows the game and keeps the right station playing. Nothing here runs on a game thread.

use crate::director::Director;
use crate::jukebox::{Jukebox, Media, Status, Wish};
use crate::mix::Loudness;
use crate::reception::Reception;
use crate::scene::Scene;
use crate::song::Song;
use crate::station::Station;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How old the last look at the game may be before the music stops. The cabin and headphones get
/// longer, since a slow frame should not interrupt them.
const STALE_AROUND: Duration = Duration::from_millis(400);
const STALE_IN_THE_EARS: Duration = Duration::from_millis(2500);
/// How long the selection must rest beside a station before it is started ahead. A wrong guess
/// holds up the right one, since the server does one thing after the other.
const REST: Duration = Duration::from_millis(300);

/// The latest look at the game, handed over by the script.
#[derive(Clone, Default)]
pub struct SceneBoard(Arc<Mutex<Option<(Instant, Scene)>>>);

impl SceneBoard {
    pub fn post(&self, now: Instant, scene: Scene) {
        *self.0.lock().unwrap() = Some((now, scene));
    }

    fn fresh(&self, now: Instant) -> Option<Scene> {
        let (seen, scene) = (*self.0.lock().unwrap())?;
        let close = scene.seated || scene.headphones.is_some();
        let limit = if close { STALE_IN_THE_EARS } else { STALE_AROUND };
        (now.saturating_duration_since(seen) <= limit).then_some(scene)
    }
}

/// What should be playing right now.
#[derive(Default)]
pub struct Deck {
    /// The station that has the sound, unless none has.
    pub on_air: Option<usize>,
    /// How far Music Assistant has turned it up.
    pub level: f32,
    /// How loud this kind of station is made.
    pub loudness: Loudness,
    /// The station that is on and its song.
    pub song: Option<(usize, Song)>,
}

pub type SharedDeck = Arc<Mutex<Deck>>;

pub struct Player {
    stations: Vec<Station>,
    /// What Music Assistant calls the game.
    speaker: String,
    jukebox: Jukebox,
    reception: Reception,
    scenes: SceneBoard,
    deck: SharedDeck,
    director: Director,
    last_station: Option<usize>,
    /// The station beside the selection and since when it is.
    beside: Option<(usize, Instant)>,
}

impl Player {
    pub fn new(
        stations: Vec<Station>,
        speaker: String,
        jukebox: Jukebox,
        reception: Reception,
        scenes: SceneBoard,
        deck: SharedDeck,
    ) -> Self {
        Self {
            stations,
            speaker,
            jukebox,
            reception,
            scenes,
            deck,
            director: Director::default(),
            last_station: None,
            beside: None,
        }
    }

    pub fn step(&mut self, now: Instant, paused: bool) {
        let scene = self.scenes.fresh(now).filter(|_| !paused);
        let heard = scene.and_then(|scene| scene.audible());
        let is_ready = heard.is_some_and(|heard| self.is_on(heard));
        let (station, is_heard) = self.director.step(now, heard, is_ready);
        if self.last_station != station {
            self.last_station = station;
            if let Some(tape) = self.tape_of(station) {
                tape.rejoin();
            }
        }
        let media = station.and_then(|station| self.stations.get(station)?.media());
        let beside = scene.and_then(|scene| scene.nearby.into_iter().flatten().next());
        let ahead = self.ahead(now, beside);
        let wanted = media.clone().map(|media| Wish { media, ahead: false });
        self.jukebox.wish(wanted.or(ahead));

        let status = media.as_ref().map(|media| self.jukebox.status(media));
        let is_on = status == Some(Status::On);
        if is_on && heard == station {
            self.note_episode(now, station, media.as_ref());
        }
        *self.deck.lock().unwrap() = Deck {
            on_air: station.filter(|_| is_heard && is_on),
            level: self.reception.level(),
            loudness: loudness_of(media.as_ref()),
            song: station.zip(status.and_then(|status| self.song(media.as_ref(), status))),
        };
    }

    fn is_on(&self, station: usize) -> bool {
        let media = self.stations.get(station).and_then(Station::media);
        media.is_some_and(|media| self.jukebox.status(&media) == Status::On)
    }

    fn tape_of(&self, station: Option<usize>) -> Option<&crate::tape::Tape> {
        self.stations.get(station?)?.tape().map(|tape| &**tape)
    }

    /// What to start before the selection reaches it.
    fn ahead(&mut self, now: Instant, beside: Option<usize>) -> Option<Wish> {
        self.beside = beside.map(|station| match self.beside {
            Some((known, since)) if known == station => (station, since),
            _ => (station, now),
        });
        let (station, since) = self.beside?;
        let media = self.stations.get(station)?.media()?;
        (now.duration_since(since) >= REST).then_some(Wish { media, ahead: true })
    }

    fn note_episode(&self, now: Instant, station: Option<usize>, media: Option<&Media>) {
        if let (Some(tape), Some(Media::Episode(order)), Some(position)) =
            (self.tape_of(station), media, self.reception.position(now))
        {
            tape.heard(order.turn, position, now);
        }
    }

    /// What is on, or else why nothing is heard.
    fn song(&self, media: Option<&Media>, status: Status) -> Option<Song> {
        match status {
            // Between its songs a radio station has nothing to show.
            Status::On if matches!(media, Some(Media::Radio(_))) => self.reception.song(),
            Status::On => self.reception.song().or_else(tuning_in),
            Status::Starting => tuning_in(),
            Status::Silent => {
                Song::new("Nothing is playing", &format!("Play something on {}", self.speaker))
            }
            Status::Failed(problem) => Song::new("Can't be played", &problem),
        }
    }
}

fn loudness_of(media: Option<&Media>) -> Loudness {
    match media {
        Some(Media::Episode(_)) => Loudness::PODCAST,
        Some(Media::Radio(_)) => Loudness::BROADCAST,
        Some(Media::Playlist(_)) | None => Loudness::MUSIC,
    }
}

fn tuning_in() -> Option<Song> {
    Song::new("Tuning in", "")
}
