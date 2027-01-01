// SPDX-License-Identifier: GPL-3.0-or-later
//! The file the player writes: `@server` is the address of Music Assistant, `@speaker` what the game
//! is called there, and each `@playlist` or `@radio` the link of a playlist or radio station that is
//! to be on the wheel.

use crate::http::Address;
use crate::music_assistant::{PLAYLIST, RADIO};

pub const TOKEN_FILE: &str = "larp-ma-radio.token";
pub const KEY_FILE: &str = "larp-ma-radio.speaker";
const SPEAKER: &str = "GTA VI";

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub server: Option<Address>,
    pub speaker: String,
    /// What Music Assistant calls the chosen playlists and radio stations, in the order of the file.
    pub stations: Vec<String>,
    pub problems: Vec<String>,
}

pub fn parse(text: &str) -> Config {
    let mut config = Config {
        server: None,
        speaker: SPEAKER.to_owned(),
        stations: Vec::new(),
        problems: Vec::new(),
    };
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Err(problem) = config.set(line) {
            config.problems.push(format!("line {}: {problem}", index + 1));
        }
    }
    config
}

impl Config {
    fn set(&mut self, line: &str) -> Result<(), &'static str> {
        const EXPECTED: &str =
            "expected @server = http://address, @speaker = name, @playlist = link or @radio = link";
        let (name, value) = line.split_once('=').ok_or(EXPECTED)?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "@server" => self.server = Some(value.parse()?),
            "@speaker" if value.is_empty() => return Err("the speaker has no name"),
            "@speaker" => self.speaker = value.to_owned(),
            "@playlist" => {
                let uri = library_uri(value, "playlists", PLAYLIST);
                self.add(uri.ok_or("expected the link of a library playlist")?);
            }
            "@radio" => {
                let uri = library_uri(value, "radios", RADIO);
                self.add(uri.ok_or("expected the link of a library radio station")?);
            }
            _ => return Err(EXPECTED),
        }
        Ok(())
    }

    fn add(&mut self, station: String) {
        if !self.stations.contains(&station) {
            self.stations.push(station);
        }
    }
}

/// Takes the address that the browser shows on one of these pages, or only the number in it.
fn library_uri(link: &str, pages: &str, kind: &str) -> Option<String> {
    let link = link.split_once('?').map_or(link, |(link, _)| link).trim_end_matches('/');
    let number = match link.rsplit_once('/') {
        Some((page, number)) => {
            let is_right =
                page.ends_with(&format!("/{pages}/library")) || format!("{page}/") == kind;
            is_right.then_some(number)?
        }
        None => link,
    };
    let is_number = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    is_number.then(|| format!("{kind}{number}"))
}

#[cfg(test)]
mod tests;
