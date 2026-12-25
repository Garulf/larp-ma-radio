// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player should hear, from the state of the car and the people in the game.

use crate::approach::Nearby;

pub type Position = [f32; 3];

/// Metres at which a parked car's radio fades out completely.
const CAR_EARSHOT: f32 = 35.0;
/// Metres at which a portable radio does.
pub const PORTABLE_EARSHOT: f32 = 60.0;
/// Metres up to which a portable radio keeps its full loudness.
const PORTABLE_REACH: f32 = 10.0;
/// Metres from which a portable radio fades faster, to end in silence.
const PORTABLE_TAIL: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarRadio {
    /// Which of our stations the car's receiver is on.
    pub station: Option<usize>,
    pub powered: bool,
    pub position: Position,
}

/// A radio that stands or lies somewhere, or is carried.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portable {
    pub station: usize,
    /// How far it is turned up, from 0 to 1.
    pub volume: f32,
    pub position: Position,
}

/// What the way from the radio to the player's ears does to the station.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Sound {
    /// In the car or on headphones.
    Clear,
    /// From inside a car the player is not in.
    #[default]
    Muffled,
    /// From the small speaker of a portable radio.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scene {
    pub seated: bool,
    pub retuning: bool,
    /// Which of our stations the player has tuned; the game reports none on foot.
    pub tuned: Option<usize>,
    /// The car the player is in or was last in.
    pub car: Option<CarRadio>,
    /// Which of our stations is on in the player's headphones.
    pub headphones: Option<usize>,
    /// The nearest portable radio that is on one of our stations.
    pub portable: Option<Portable>,
    pub player: Position,
    pub camera: Position,
    pub camera_right: Position,
    pub speech: bool,
    pub cinematic: bool,
    /// Our stations that the selection on the wheel is about to reach.
    pub nearby: Nearby,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Audible {
    pub station: usize,
    pub left: f32,
    pub right: f32,
    pub sound: Sound,
}

/// A radio somewhere around the player and how loud it is there.
struct Source {
    station: usize,
    position: Position,
    level: f32,
    sound: Sound,
}

impl Scene {
    /// The one station to play. The car the player sits in covers their headphones, and both cover
    /// the radios around.
    pub fn audible(&self) -> Option<Audible> {
        let in_the_ears = |station| Audible { station, left: 1.0, right: 1.0, sound: Sound::Clear };
        if let Some(station) = self.driving_to().or(self.headphones) {
            return Some(in_the_ears(station));
        }
        [self.parked_car(), self.portable_radio()]
            .into_iter()
            .flatten()
            .max_by(|one, other| one.level.total_cmp(&other.level))
            .map(|source| self.place(source))
    }

    fn driving_to(&self) -> Option<usize> {
        let car = self.car.filter(|car| self.seated && car.powered && !self.retuning)?;
        car.station.filter(|station| self.tuned == Some(*station))
    }

    fn parked_car(&self) -> Option<Source> {
        let car = self.car.filter(|car| !self.seated && car.powered)?;
        let fade = |metres: f32| (1.0 - metres / CAR_EARSHOT).max(0.0).powi(2);
        self.heard_from(car.station?, car.position, Sound::Muffled, fade)
    }

    fn portable_radio(&self) -> Option<Source> {
        let Portable { station, volume, position } = self.portable?;
        let fade = |metres: f32| {
            let tail = (PORTABLE_EARSHOT - metres) / (PORTABLE_EARSHOT - PORTABLE_TAIL);
            volume * (PORTABLE_REACH / metres).min(1.0) * tail.clamp(0.0, 1.0)
        };
        self.heard_from(station, position, Sound::Open, fade)
    }

    /// A radio's sound at the player, unless it is out of earshot.
    fn heard_from(
        &self,
        station: usize,
        position: Position,
        sound: Sound,
        level_at: impl Fn(f32) -> f32,
    ) -> Option<Source> {
        let metres = length(from(self.player, position));
        let level = level_at(metres);
        (metres.is_finite() && level > 0.0).then_some(Source { station, position, level, sound })
    }

    fn place(&self, source: Source) -> Audible {
        let pan = self.side_of(source.position);
        Audible {
            station: source.station,
            left: source.level * ((1.0 - pan) * 0.5).sqrt(),
            right: source.level * ((1.0 + pan) * 0.5).sqrt(),
            sound: source.sound,
        }
    }

    /// -1 for a place directly left of the camera, 1 for directly right, seen from above.
    fn side_of(&self, place: Position) -> f32 {
        let ground = |v: Position| [v[0], v[1], 0.0];
        let toward = ground(from(self.camera, place));
        let right = ground(self.camera_right);
        let scale = length(toward) * length(right);
        if scale.is_nan() || scale <= 0.0001 {
            return 0.0;
        }
        ((toward[0] * right[0] + toward[1] * right[1]) / scale).clamp(-1.0, 1.0)
    }
}

fn from(start: Position, end: Position) -> Position {
    std::array::from_fn(|axis| end[axis] - start[axis])
}

fn length(v: Position) -> f32 {
    v.iter().map(|axis| axis * axis).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests;
