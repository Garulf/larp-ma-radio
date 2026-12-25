// SPDX-License-Identifier: GPL-3.0-or-later
//! The song and artist shown under a station's name.

/// Longer lines would not fit on the wheel, and the game's labels hold 511 bytes.
const LONGEST_LINE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    /// Empty when the stream does not say.
    pub artist: String,
}

impl Song {
    /// Reads the `Artist - Title` that stations send. Music Assistant sends the station's name while
    /// nothing plays, which is no song.
    pub fn from_stream(text: &str, station: &str) -> Option<Self> {
        if text.trim().eq_ignore_ascii_case(station.trim()) {
            return None;
        }
        let (artist, title) = text.split_once(" - ").unwrap_or(("", text));
        let (artist, title) = (line(artist), line(title));
        match (artist.is_empty(), title.is_empty()) {
            (true, true) => None,
            (false, true) => Some(Self { title: artist, artist: title }),
            _ => Some(Self { title, artist }),
        }
    }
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
