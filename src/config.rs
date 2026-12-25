// SPDX-License-Identifier: GPL-3.0-or-later
//! The station list the player writes: one `Name = http://address` per line. `@server` is the
//! address of Music Assistant and `@playlists` that of a Web Broadcast station for playlists; there may be several.

use crate::http::StreamUrl;

pub const TOKEN_FILE: &str = "larp-ma-radio.token";
pub const MAX_STATIONS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationConfig {
    pub name: String,
    pub url: StreamUrl,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StationList {
    pub stations: Vec<StationConfig>,
    pub server: Option<StreamUrl>,
    /// With several, playlists next to each other can be ready at once.
    pub playlists: Vec<StreamUrl>,
    pub problems: Vec<String>,
}

pub fn parse(text: &str) -> StationList {
    let mut list = StationList::default();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let result = match line.strip_prefix('@') {
            Some(setting) => list.set(setting),
            None => list.add_station(line),
        };
        if let Err(problem) = result {
            list.problems.push(format!("line {}: {problem}", index + 1));
        }
    }
    list
}

impl StationList {
    fn set(&mut self, line: &str) -> Result<(), &'static str> {
        let (name, address) = line.split_once('=').ok_or("expected @name = http://address")?;
        let address = address.trim().parse();
        match name.trim().to_ascii_lowercase().as_str() {
            "server" => self.server = Some(address?),
            "playlists" => self.playlists.push(address?),
            _ => return Err("the settings are @server and @playlists"),
        }
        Ok(())
    }

    fn add_station(&mut self, line: &str) -> Result<(), &'static str> {
        if self.stations.len() == MAX_STATIONS {
            return Err("only the first 16 stations are used");
        }
        self.stations.push(parse_station(line)?);
        Ok(())
    }
}

fn parse_station(line: &str) -> Result<StationConfig, &'static str> {
    let (name, address) = line.split_once('=').ok_or("expected Name = http://address")?;
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err("the station has no name");
    }
    Ok(StationConfig { name, url: address.trim().parse()? })
}

#[cfg(test)]
mod tests;
