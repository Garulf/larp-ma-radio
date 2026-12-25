// SPDX-License-Identifier: GPL-3.0-or-later
//! The file the player writes: `@server` is the address of Music Assistant, and `@speaker` what the
//! game is called there.

use crate::http::Address;

pub const TOKEN_FILE: &str = "larp-ma-radio.token";
pub const KEY_FILE: &str = "larp-ma-radio.speaker";
const SPEAKER: &str = "GTA VI";

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub server: Option<Address>,
    pub speaker: String,
    pub problems: Vec<String>,
}

pub fn parse(text: &str) -> Config {
    let mut config = Config { server: None, speaker: SPEAKER.to_owned(), problems: Vec::new() };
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
        const EXPECTED: &str = "expected @server = http://address or @speaker = name";
        let (name, value) = line.split_once('=').ok_or(EXPECTED)?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "@server" => self.server = Some(value.parse()?),
            "@speaker" if value.is_empty() => return Err("the speaker has no name"),
            "@speaker" => self.speaker = value.to_owned(),
            _ => return Err(EXPECTED),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
