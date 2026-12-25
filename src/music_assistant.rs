// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of Music Assistant's API that turn playlists into stations.

use crate::http::{self, StreamUrl};
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

const API: &str = "/api";
const LIST: &str = "music/playlists/library_items";
const BROADCAST: &str = "web_broadcast";
const SMART: &str = "smart_playlist";
const MOST_PLAYLISTS: u32 = 500;
const COVER_SIZE: u32 = 512;

/// The server and the access token to use it with. The token must never reach the log.
#[derive(Clone)]
pub struct Server {
    address: StreamUrl,
    token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub name: String,
    pub uri: String,
    /// What the server calls its cover.
    pub cover: Option<String>,
}

impl Server {
    /// `token` is the text of the token file.
    pub fn new(address: StreamUrl, token: &str) -> Result<Self, &'static str> {
        let token = token.trim_start_matches('\u{feff}').trim();
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err("the token file must hold one access token and nothing else");
        }
        Ok(Self { address, token: token.to_owned() })
    }

    /// The favorite playlists, then the smart ones that are not among them.
    pub fn playlists(&self) -> Result<Vec<Playlist>, String> {
        let favorites = self.ask(LIST, json!({"favorite": true, "limit": MOST_PLAYLISTS}))?;
        let all = self.ask(LIST, json!({"limit": MOST_PLAYLISTS}))?;
        let smart = entries(&all).filter(|playlist| is_smart(playlist));
        let mut playlists: Vec<Playlist> = Vec::new();
        for playlist in entries(&favorites).chain(smart).filter_map(Playlist::read) {
            if !playlists.iter().any(|known| known.uri == playlist.uri) {
                playlists.push(playlist);
            }
        }
        Ok(playlists)
    }

    fn ask(&self, command: &str, args: Value) -> Result<Value, String> {
        let question = json!({"message_id": "1", "command": command, "args": args}).to_string();
        let answer = http::post_json(&self.address.at(API), &self.token, &question);
        let answer = answer.map_err(|problem| match problem.contains("answered 401") {
            true => "Music Assistant refused the token".to_owned(),
            false => format!("Music Assistant: {command}: {problem}"),
        })?;
        serde_json::from_slice(&answer)
            .map_err(|_| format!("Music Assistant: {command}: the answer is not JSON"))
    }

    /// The picture the server shows for a playlist.
    pub fn cover(&self, playlist: &Playlist) -> Option<Vec<u8>> {
        let id = playlist.cover.as_ref()?;
        http::get(&self.address.at(&format!("/imageproxy/{id}?size={COVER_SIZE}&fmt=jpeg"))).ok()
    }
}

impl Playlist {
    fn read(entry: &Value) -> Option<Self> {
        let text = |value: &Value| Some(value.as_str()?.to_owned());
        Some(Self {
            name: text(&entry["name"])?,
            uri: text(&entry["uri"])?,
            cover: text(&entry["metadata"]["images"][0]["proxy_id"]),
        })
    }
}

fn entries(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn is_smart(playlist: &Value) -> bool {
    entries(&playlist["provider_mappings"]).any(|mapping| mapping["provider_domain"] == SMART)
}

/// A Web Broadcast station that plays one playlist or another, as asked.
pub struct Jukebox {
    server: Server,
    station: StreamUrl,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    queue: Option<String>,
    playlist: Option<String>,
}

impl Jukebox {
    pub fn new(server: Server, station: StreamUrl) -> Self {
        Self { server, station, state: Mutex::default() }
    }

    pub fn station(&self) -> &StreamUrl {
        &self.station
    }

    /// Puts a playlist on, unless it was the last one put on. `wanted` is asked again once an
    /// earlier playlist is dealt with, as the player may have tuned on by then.
    pub fn put_on(&self, playlist: &str, wanted: impl Fn() -> bool) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !wanted() || state.playlist.as_deref() == Some(playlist) {
            return Ok(());
        }
        let queue = match &state.queue {
            Some(queue) => queue.clone(),
            None => state.queue.insert(self.find_queue()?).clone(),
        };
        state.playlist = None;
        let media = json!({
            "queue_id": queue, "media": playlist, "option": "replace", "shuffle": true,
        });
        self.server.ask("player_queues/play_media", media)?;
        let repeat = json!({"queue_id": queue, "repeat_mode": "all"});
        self.server.ask("player_queues/repeat", repeat)?;
        state.playlist = Some(playlist.to_owned());
        Ok(())
    }

    fn find_queue(&self) -> Result<String, String> {
        let players = self.server.ask("players/all", json!({}))?;
        let protocol = format!("{BROADCAST}_{}", self.station.file_stem());
        let ours = entries(&players).find(|player| {
            player["provider"] == BROADCAST
                && entries(&player["protocols"]).any(|known| known["protocol_id"] == protocol)
        });
        ours.and_then(|player| Some(player["player_id"].as_str()?.to_owned())).ok_or_else(|| {
            format!("Music Assistant has no Web Broadcast station at {}", self.station)
        })
    }
}

#[cfg(test)]
mod tests;
