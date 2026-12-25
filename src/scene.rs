// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player should hear, from the state of the car and the people in the game.

pub type Position = [f32; 3];

/// Metres at which a parked car's radio fades out completely.
const EARSHOT: f32 = 35.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarRadio {
    /// Which of our stations the car's receiver is on.
    pub station: Option<usize>,
    pub powered: bool,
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
    pub player: Position,
    pub camera: Position,
    pub camera_right: Position,
    pub speech: bool,
    pub cinematic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Audible {
    pub station: usize,
    pub left: f32,
    pub right: f32,
    pub in_cabin: bool,
}

impl Scene {
    pub fn audible(&self) -> Option<Audible> {
        let car = self.car?;
        let station = car.station.filter(|_| car.powered)?;
        if self.seated {
            let settled = !self.retuning && self.tuned == Some(station);
            return settled.then_some(Audible { station, left: 1.0, right: 1.0, in_cabin: true });
        }
        let metres = length(from(self.player, car.position));
        if metres.is_nan() || metres >= EARSHOT {
            return None;
        }
        let level = (1.0 - metres / EARSHOT).powi(2);
        let pan = self.side_of(car.position);
        Some(Audible {
            station,
            left: level * ((1.0 - pan) * 0.5).sqrt(),
            right: level * ((1.0 + pan) * 0.5).sqrt(),
            in_cabin: false,
        })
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
