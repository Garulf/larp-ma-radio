// SPDX-License-Identifier: GPL-3.0-or-later
//! Follows the game and keeps the right station playing. Nothing here runs on a game thread.

use crate::director::{Director, Target};
use crate::scene::Scene;
use crate::song::Song;
use crate::station::Station;
use crate::station_stream::{SharedBuffer, StationStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How old the last look at the game may be before the music stops. The cabin and headphones get
/// longer, since a slow frame should not interrupt them.
const STALE_AROUND: Duration = Duration::from_millis(400);
const STALE_IN_THE_EARS: Duration = Duration::from_millis(2500);
const UNDER_SPEECH: f32 = 0.48;
const UNDER_CINEMATIC: f32 = 0.35;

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

/// What the sound output should be playing right now.
#[derive(Default)]
pub struct Deck {
    pub audio: Option<SharedBuffer>,
    pub target: Target,
    /// The station that is on and its song.
    pub song: Option<(usize, Song)>,
}

pub type SharedDeck = Arc<Mutex<Deck>>;

pub struct Player {
    stations: Vec<Station>,
    log: Sender<String>,
    scenes: SceneBoard,
    deck: SharedDeck,
    director: Director,
    /// The station that is on and those that may be next.
    streams: Vec<(usize, StationStream)>,
}

impl Player {
    pub fn new(
        stations: Vec<Station>,
        scenes: SceneBoard,
        deck: SharedDeck,
        log: Sender<String>,
    ) -> Self {
        Self { stations, log, scenes, deck, director: Director::default(), streams: Vec::new() }
    }

    /// `volume` is the game's radio volume, or none while the game is paused.
    pub fn step(&mut self, now: Instant, volume: Option<f32>) {
        let scene = self.scenes.fresh(now).filter(|_| volume.is_some());
        let heard = scene.and_then(|scene| scene.audible());
        let is_ready = |station| self.streams.iter().any(|(known, _)| *known == station);
        let (station, target) = self.director.step(now, heard, is_ready);
        let nearby = scene.map(|scene| scene.nearby).unwrap_or_default();
        let browsing = nearby.iter().any(Option::is_some);
        let selected = heard.map(|heard| heard.station).filter(|_| browsing);
        self.receive(selected.into_iter().chain(station).chain(nearby.into_iter().flatten()));
        let playing = self.streams.iter().find(|(index, _)| Some(*index) == station);
        let level = volume.unwrap_or(0.0) * scene.map_or(1.0, |scene| ducking(&scene));
        if let (Some(heard), Some((index, _))) = (heard, playing)
            && heard.station == *index
            && let Some(tape) = self.stations[*index].tape()
        {
            tape.heard(now);
        }
        let song = playing.and_then(|(index, stream)| Some((*index, stream.song()?)));
        *self.deck.lock().unwrap() = Deck {
            song,
            audio: playing.map(|(_, stream)| stream.buffer()),
            target: Target {
                left: target.left * level,
                right: target.right * level,
                sound: target.sound,
            },
        };
    }
}

impl Player {
    /// Keeps connections to these stations only. Where two exclude each other, the first wins.
    fn receive(&mut self, stations: impl Iterator<Item = usize>) {
        let mut wanted: Vec<usize> = Vec::new();
        for index in stations {
            let Some(station) = self.stations.get(index) else { continue };
            let taken = |other: &usize| *other == index || station.excludes(&self.stations[*other]);
            if !wanted.iter().any(taken) {
                wanted.push(index);
            }
        }
        let mut open = std::mem::take(&mut self.streams);
        open.retain(|(index, _)| wanted.contains(index));
        for index in wanted {
            let stream = match open.iter().position(|(known, _)| *known == index) {
                Some(place) => open.swap_remove(place).1,
                None => StationStream::start(self.stations[index].clone(), self.log.clone()),
            };
            self.streams.push((index, stream));
        }
    }
}

fn ducking(scene: &Scene) -> f32 {
    match scene {
        Scene { cinematic: true, .. } => UNDER_CINEMATIC,
        Scene { speech: true, .. } => UNDER_SPEECH,
        _ => 1.0,
    }
}
