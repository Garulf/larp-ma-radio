// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of Music Assistant's API that turn playlists into stations and play podcasts.

use crate::http::{self, StreamUrl};
use crate::podcasts::{Episode, MOST_EPISODES, MOST_SHOWS, Numbers, Show};
use crate::song::line;
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

const API: &str = "/api";
const LIST: &str = "music/playlists/library_items";
const PODCASTS: &str = "music/podcasts/library_items";
const EPISODES: &str = "music/podcasts/podcast_episodes";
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

    /// The favorite podcasts with their latest episodes. One without episodes is left out.
    pub fn podcasts(&self) -> Result<Vec<Show>, String> {
        let favorites = self.ask(PODCASTS, json!({"favorite": true, "limit": MOST_SHOWS}))?;
        let answers: Vec<_> = std::thread::scope(|scope| {
            let ask = |podcast| scope.spawn(move || (podcast, self.episodes_of(podcast)));
            let threads: Vec<_> = entries(&favorites).take(MOST_SHOWS).map(ask).collect();
            threads.into_iter().filter_map(|thread| thread.join().ok()).collect()
        });
        let mut numbers = Numbers::default();
        let mut shows = Vec::new();
        for (podcast, answer) in answers {
            let (episodes, cover) = answer?;
            let read = |episode| read_episode(episode, &mut numbers);
            let episodes: Vec<_> =
                entries(&episodes).take(MOST_EPISODES).filter_map(read).collect();
            let (Some(name), Some(uri)) = (podcast["name"].as_str(), podcast["uri"].as_str())
            else {
                continue;
            };
            if !episodes.is_empty() {
                shows.push(Show { key: numbers.number(uri), name: line(name), cover, episodes });
            }
        }
        Ok(shows)
    }

    fn episodes_of(&self, podcast: &Value) -> Result<(Value, Option<Vec<u8>>), String> {
        let question = json!({
            "item_id": podcast["item_id"],
            "provider_instance_id_or_domain": podcast["provider"],
            "limit": MOST_EPISODES,
        });
        Ok((self.ask(EPISODES, question)?, self.picture(cover_of(podcast).as_deref())))
    }

    /// Where an episode was left, on whatever device, in seconds.
    fn resume_position(&self, uri: &str) -> Result<f32, String> {
        self.ask("music/item_by_uri", json!({"uri": uri})).map(|episode| resume_of(&episode))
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
        self.picture(playlist.cover.as_deref())
    }

    fn picture(&self, id: Option<&str>) -> Option<Vec<u8>> {
        let id = id?;
        http::get(&self.address.at(&format!("/imageproxy/{id}?size={COVER_SIZE}&fmt=jpeg"))).ok()
    }
}

impl Playlist {
    fn read(entry: &Value) -> Option<Self> {
        let text = |value: &Value| Some(value.as_str()?.to_owned());
        Some(Self {
            name: text(&entry["name"])?,
            uri: text(&entry["uri"])?,
            cover: cover_of(entry),
        })
    }
}

fn cover_of(entry: &Value) -> Option<String> {
    Some(entry["metadata"]["images"][0]["proxy_id"].as_str()?.to_owned())
}

fn read_episode(entry: &Value, numbers: &mut Numbers) -> Option<Episode> {
    let uri = entry["uri"].as_str()?.to_owned();
    Some(Episode {
        track_list: numbers.number(&uri),
        title: line(entry["name"].as_str()?),
        uri,
        length: entry["duration"].as_f64().unwrap_or(0.0) as f32,
        resume: resume_of(entry),
    })
}

fn resume_of(episode: &Value) -> f32 {
    match episode["fully_played"].as_bool() {
        Some(true) => 0.0,
        _ => episode["resume_position_ms"].as_f64().unwrap_or(0.0) as f32 / 1000.0,
    }
}

fn entries(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn is_smart(playlist: &Value) -> bool {
    entries(&playlist["provider_mappings"]).any(|mapping| mapping["provider_domain"] == SMART)
}

/// A Web Broadcast station that plays one thing or another, as asked.
pub struct Jukebox {
    server: Server,
    station: StreamUrl,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    queue: Option<String>,
    /// The playlist or episode last put on.
    media: Option<String>,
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
        if !wanted() || state.media.as_deref() == Some(playlist) {
            return Ok(());
        }
        let queue = self.queue(&mut state)?;
        state.media = None;
        let media = json!({
            "queue_id": queue, "media": playlist, "option": "replace", "shuffle": true,
        });
        self.server.ask("player_queues/play_media", media)?;
        let repeat = json!({"queue_id": queue, "repeat_mode": "all"});
        self.server.ask("player_queues/repeat", repeat)?;
        state.media = Some(playlist.to_owned());
        Ok(())
    }

    /// Puts an episode on at a position in seconds, or else where the server has it. Gives the
    /// position it is put on at.
    pub fn put_on_episode(&self, uri: &str, from: Option<f32>) -> Result<f32, String> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = self.queue(&mut state)?;
        let resume = self.server.resume_position(uri)?;
        let from = from.unwrap_or(resume);
        // Until all is done, what is on is not known.
        if state.media.take().as_deref() != Some(uri) {
            let media = json!({"queue_id": queue, "media": uri, "option": "replace"});
            self.server.ask("player_queues/play_media", media)?;
        }
        // The server takes the start of an episode to mean where it was left.
        let position = from.max(1.0) as u32;
        let seek = json!({"queue_id": queue, "position": position});
        self.server.ask("player_queues/seek", seek)?;
        state.media = Some(uri.to_owned());
        Ok(from)
    }

    fn queue(&self, state: &mut State) -> Result<String, String> {
        match &state.queue {
            Some(queue) => Ok(queue.clone()),
            None => Ok(state.queue.insert(self.find_queue()?).clone()),
        }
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
