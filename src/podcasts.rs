// SPDX-License-Identifier: GPL-3.0-or-later
//! Podcasts the way the game keeps its own: shows with episodes, which it knows by number.

use std::collections::HashSet;

/// The station on which the game plays its own podcasts, and which is ours while one of ours is on.
pub const STATION: u32 = 0x4854_8c26;
/// Podcasts beyond these would have no picture.
pub const MOST_SHOWS: usize = crate::artwork::SHOW_SLOTS.len();
pub const MOST_EPISODES: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub key: u32,
    pub name: String,
    pub cover: Option<Vec<u8>>,
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    /// The game takes this for one of its track lists. It ends up in saved games, so an episode
    /// always gets the same.
    pub track_list: u32,
    pub title: String,
    pub uri: String,
    /// In seconds, or 0 if the server does not know.
    pub length: f32,
    /// Where the server has it, in seconds.
    pub resume: f32,
}

/// Gives out the numbers, each only once.
#[derive(Default)]
pub struct Numbers(HashSet<u32>);

impl Numbers {
    /// A number that follows from the text (FNV-1a), so that it is the same the next time.
    pub fn number(&mut self, text: &str) -> u32 {
        let hash = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let mut number = text.bytes().fold(0x811c_9dc5, hash);
        while number == 0 || !self.0.insert(number) {
            number = number.wrapping_add(1);
        }
        number
    }
}

#[cfg(test)]
mod tests;
