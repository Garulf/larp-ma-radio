// SPDX-License-Identifier: GPL-3.0-or-later
//! The station list the player writes: one `Name = http://address` per line.

use crate::http::StreamUrl;

pub const MAX_STATIONS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationConfig {
    pub name: String,
    pub url: StreamUrl,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StationList {
    pub stations: Vec<StationConfig>,
    pub problems: Vec<String>,
}

pub fn parse(text: &str) -> StationList {
    let mut list = StationList::default();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let result = if list.stations.len() == MAX_STATIONS {
            Err("only the first 16 stations are used")
        } else {
            parse_station(line)
        };
        match result {
            Ok(station) => list.stations.push(station),
            Err(problem) => list.problems.push(format!("line {}: {problem}", index + 1)),
        }
    }
    list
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
