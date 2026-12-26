// SPDX-License-Identifier: GPL-3.0-or-later
//! Which of our stations the player should hear. How it sounds from where they are is up to the game.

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
    /// Our stations that the selection on the wheel is about to reach.
    pub nearby: Nearby,
}

/// A radio somewhere around the player and about how loud it is there.
struct Source {
    station: usize,
    level: f32,
}

impl Scene {
    /// The one station to play. The car the player sits in covers their headphones, and both cover
    /// the radios around.
    pub fn audible(&self) -> Option<usize> {
        self.driving_to().or(self.headphones).or_else(|| {
            let around = [self.parked_car(), self.portable_radio()].into_iter().flatten();
            around.max_by(|one, other| one.level.total_cmp(&other.level)).map(|it| it.station)
        })
    }

    fn driving_to(&self) -> Option<usize> {
        let car = self.car.filter(|car| self.seated && car.powered && !self.retuning)?;
        car.station.filter(|station| self.tuned == Some(*station))
    }

    fn parked_car(&self) -> Option<Source> {
        let car = self.car.filter(|car| !self.seated && car.powered)?;
        let fade = |metres: f32| (1.0 - metres / CAR_EARSHOT).max(0.0).powi(2);
        self.heard_from(car.station?, car.position, fade)
    }

    fn portable_radio(&self) -> Option<Source> {
        let Portable { station, volume, position } = self.portable?;
        let fade = |metres: f32| {
            let tail = (PORTABLE_EARSHOT - metres) / (PORTABLE_EARSHOT - PORTABLE_TAIL);
            volume * (PORTABLE_REACH / metres).min(1.0) * tail.clamp(0.0, 1.0)
        };
        self.heard_from(station, position, fade)
    }

    /// A radio's sound at the player, unless it is out of earshot.
    fn heard_from(
        &self,
        station: usize,
        position: Position,
        level_at: impl Fn(f32) -> f32,
    ) -> Option<Source> {
        let metres = distance(self.player, position);
        let level = level_at(metres);
        (metres.is_finite() && level > 0.0).then_some(Source { station, level })
    }
}

fn distance(one: Position, other: Position) -> f32 {
    one.iter().zip(other).map(|(one, other)| (one - other).powi(2)).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests;
