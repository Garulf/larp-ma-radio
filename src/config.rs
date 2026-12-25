// SPDX-License-Identifier: GPL-3.0-or-later
//! The file the player writes: `@server` is the address of Music Assistant, `@speaker` what the game
//! is called there, and each `@playlist` the link of a playlist that is to be a station.

use crate::http::Address;

pub const TOKEN_FILE: &str = "larp-ma-radio.token";
pub const KEY_FILE: &str = "larp-ma-radio.speaker";
const SPEAKER: &str = "GTA VI";

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub server: Option<Address>,
    pub speaker: String,
    /// What Music Assistant calls the chosen playlists, in the order of the file.
    pub playlists: Vec<String>,
    pub problems: Vec<String>,
}

pub fn parse(text: &str) -> Config {
    let mut config = Config {
        server: None,
        speaker: SPEAKER.to_owned(),
        playlists: Vec::new(),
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
            "expected @server = http://address, @speaker = name or @playlist = link";
        let (name, value) = line.split_once('=').ok_or(EXPECTED)?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "@server" => self.server = Some(value.parse()?),
            "@speaker" if value.is_empty() => return Err("the speaker has no name"),
            "@speaker" => self.speaker = value.to_owned(),
            "@playlist" => {
                let uri = playlist_uri(value).ok_or("expected the link of a library playlist")?;
                if !self.playlists.contains(&uri) {
                    self.playlists.push(uri);
                }
            }
            _ => return Err(EXPECTED),
        }
        Ok(())
    }
}

/// Takes the address that the browser shows for a playlist, or only its number.
fn playlist_uri(link: &str) -> Option<String> {
    let link = link.split_once('?').map_or(link, |(link, _)| link).trim_end_matches('/');
    let number = match link.rsplit_once('/') {
        Some((page, number)) => {
            let is_playlist = page.ends_with("/playlists/library") || page == "library://playlist";
            is_playlist.then_some(number)?
        }
        None => link,
    };
    let is_number = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    is_number.then(|| format!("library://playlist/{number}"))
}

#[cfg(test)]
mod tests;
