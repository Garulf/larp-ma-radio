// SPDX-License-Identifier: GPL-3.0-or-later
//! The song and artist shown under a station's name.

/// Longer lines would not fit on the wheel, and the game's labels hold 511 bytes.
const LONGEST_LINE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    /// Empty when the server does not say.
    pub artist: String,
}

impl Song {
    /// None if there is nothing to show.
    pub fn new(title: &str, artist: &str) -> Option<Self> {
        if is_cart(title) || is_cart(artist) {
            return None;
        }
        let (title, artist) = (line(title), line(artist));
        match (title.is_empty(), artist.is_empty()) {
            (true, true) => None,
            (true, false) => Some(Self { title: artist, artist: title }),
            _ => Some(Self { title, artist }),
        }
    }
}

/// The notes that iHeart's stations send with their jingles instead of a title.
fn is_cart(text: &str) -> bool {
    text.contains("song_spot=") || text.trim_start().starts_with("text=\"")
}

/// Gives each new song labels the game has not just shown, so that it looks the text up again.
pub struct SongLabels {
    first: u32,
    turn: u32,
}

impl SongLabels {
    pub const COUNT: u32 = 8;

    pub fn new(first: u32) -> Self {
        Self { first, turn: 0 }
    }

    /// The labels for the next song's title and artist.
    pub fn take_pair(&mut self) -> (u32, u32) {
        let title = self.first + self.turn;
        self.turn = (self.turn + 2) % Self::COUNT;
        (title, title + 1)
    }
}

/// Text the wheel can show: `~` starts a code in the game's texts, so it can not stay.
pub fn line(text: &str) -> String {
    let clean: String = text.chars().filter(|c| *c != '~' && !c.is_control()).collect();
    let clean = clean.trim();
    if clean.chars().count() <= LONGEST_LINE {
        return clean.to_owned();
    }
    clean.chars().take(LONGEST_LINE - 1).chain(['…']).collect()
}

#[cfg(test)]
mod tests;
