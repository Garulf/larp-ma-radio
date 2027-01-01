// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of Music Assistant's API that find playlists, radio stations and podcasts and play
//! them on a speaker.

use crate::clock::Track;
use crate::http::{self, Address};
use crate::podcasts::{Episode, MOST_EPISODES, MOST_SHOWS, Numbers, Show};
use crate::song::line;
use serde_json::{Value, json};

/// What the links of the library's playlists and radio stations begin with.
pub const PLAYLIST: &str = "library://playlist/";
pub const RADIO: &str = "library://radio/";
const API: &str = "/api";
const LIST: &str = "music/playlists/library_items";
const RADIOS: &str = "music/radios/library_items";
const PODCASTS: &str = "music/podcasts/library_items";
const SONGS: &str = "music/playlists/playlist_tracks";
const EPISODES: &str = "music/podcasts/podcast_episodes";
const SMART: &str = "smart_playlist";
const MOST_ITEMS: u32 = 500;
const COVER_SIZE: u32 = 512;

/// The server and the access token to use it with. The token must never reach the log.
#[derive(Clone)]
pub struct Server {
    address: Address,
    token: String,
}

/// A playlist or radio station.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryItem {
    pub name: String,
    pub uri: String,
    /// What the server calls its cover.
    pub cover: Option<String>,
}

/// The state of a player's queue.
#[derive(Debug, PartialEq)]
pub struct Queue {
    pub id: String,
    pub is_playing: bool,
    /// It has come to its end, or what was on broke off. A pause is something else.
    pub is_over: bool,
    /// The playlist it was filled from, or else the one thing that is on.
    pub holds: Option<String>,
    /// What the services call the song that is on, if it was not filled from a playlist.
    pub song_ids: Vec<String>,
    pub length: usize,
}

impl Server {
    /// `token` is the text of the token file.
    pub fn new(address: Address, token: &str) -> Result<Self, &'static str> {
        let token = token.trim_start_matches('\u{feff}').trim();
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err("the token file must hold one access token and nothing else");
        }
        Ok(Self { address, token: token.to_owned() })
    }

    /// The chosen playlists and radio stations in their order. If none is chosen, the favorite
    /// playlists and then the smart ones that are not among them.
    pub fn lineup(&self, chosen: &[String]) -> Result<Vec<LibraryItem>, String> {
        if !chosen.is_empty() {
            let all_of = |list, kind| match chosen.iter().any(|uri| uri.starts_with(kind)) {
                true => self.ask(list, json!({"limit": MOST_ITEMS})),
                false => Ok(Value::Null),
            };
            let (playlists, radios) = (all_of(LIST, PLAYLIST)?, all_of(RADIOS, RADIO)?);
            let find = |uri: &String| {
                entries(&playlists).chain(entries(&radios)).find(|item| item["uri"] == **uri)
            };
            return Ok(chosen.iter().filter_map(find).filter_map(LibraryItem::read).collect());
        }
        let favorites = self.ask(LIST, json!({"favorite": true, "limit": MOST_ITEMS}))?;
        let all = self.ask(LIST, json!({"limit": MOST_ITEMS}))?;
        let smart = entries(&all).filter(|playlist| is_smart(playlist));
        let mut playlists: Vec<LibraryItem> = Vec::new();
        for playlist in entries(&favorites).chain(smart).filter_map(LibraryItem::read) {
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
    pub fn resume_position(&self, uri: &str) -> Result<f32, String> {
        self.ask("music/item_by_uri", json!({"uri": uri})).map(|episode| resume_of(&episode))
    }

    /// The queue of the speaker with this id.
    pub fn queue_of(&self, speaker: &str) -> Result<String, String> {
        let players = self.ask("players/all", json!({}))?;
        let is_ours = |player: &&Value| {
            entries(&player["protocols"]).any(|known| known["protocol_id"] == speaker)
        };
        let ours = entries(&players).find(is_ours);
        let id = ours.and_then(|player| player["player_id"].as_str());
        id.map(str::to_owned).ok_or_else(|| "Music Assistant does not list the speaker".to_owned())
    }

    pub fn queue(&self, id: String) -> Result<Queue, String> {
        let queue = self.ask("player_queues/get", json!({"queue_id": id}))?;
        let source = &queue["sources"][0]["uri"];
        let on = &queue["current_item"]["media_item"];
        Ok(Queue {
            id,
            is_playing: queue["state"] == "playing",
            is_over: queue["state"] == "idle",
            holds: source.as_str().or(on["uri"].as_str()).map(str::to_owned),
            song_ids: if source.is_null() { ids_of(on) } else { Vec::new() },
            length: queue["items"].as_u64().unwrap_or(0) as usize,
        })
    }

    /// The songs of a playlist that can be played.
    pub fn songs(&self, playlist: &str) -> Result<Vec<Track>, String> {
        let (provider, id) = playlist
            .split_once("://playlist/")
            .ok_or_else(|| format!("{playlist} is not a playlist"))?;
        let question = json!({"item_id": id, "provider_instance_id_or_domain": provider});
        let songs = self.ask(SONGS, question)?;
        let is_playable = |song: &&Value| song["is_playable"] != false;
        let read = |song: &Value| Track {
            ids: ids_of(song),
            seconds: song["duration"].as_f64().unwrap_or(0.0),
            entry: song.clone(),
        };
        Ok(entries(&songs).filter(is_playable).map(read).collect())
    }

    /// Fills a queue with songs as the server described them, but starts none. With their links
    /// alone it would look up every one first.
    pub fn fill(&self, queue: &str, songs: Vec<Value>) -> Result<(), String> {
        self.ask("player_queues/clear", json!({"queue_id": queue}))?;
        let media = json!({"queue_id": queue, "media": songs, "option": "add", "shuffle": false});
        self.ask("player_queues/play_media", media).map(drop)
    }

    /// Starts the song at a place of the queue, some seconds into it.
    pub fn start(&self, queue: &str, index: usize, seconds: u32) -> Result<(), String> {
        let song = json!({"queue_id": queue, "index": index, "seek_position": seconds});
        self.ask("player_queues/play_index", song).map(drop)
    }

    /// Lets the songs of a queue run into each other.
    pub fn crossfade(&self, queue: &str) -> Result<(), String> {
        let crossfade = json!({"queue_id": queue, "crossfade_enabled": true});
        self.ask("player_queues/crossfade", crossfade).map(drop)
    }

    /// Fills a queue with one episode or radio station and starts it.
    pub fn play(&self, queue: &str, uri: &str) -> Result<(), String> {
        let media = json!({
            "queue_id": queue, "media": uri, "option": "replace", "shuffle": false,
        });
        self.ask("player_queues/play_media", media).map(drop)
    }

    /// Makes a queue start over at its end.
    pub fn repeat(&self, queue: &str) -> Result<(), String> {
        let repeat = json!({"queue_id": queue, "repeat_mode": "all"});
        self.ask("player_queues/repeat", repeat).map(drop)
    }

    /// Goes to a place in what is on, in seconds, and plays from there.
    pub fn seek(&self, queue: &str, seconds: f32) -> Result<(), String> {
        // The server takes the start of an episode to mean where it was left.
        let position = seconds.max(1.0) as u32;
        let seek = json!({"queue_id": queue, "position": position});
        self.ask("player_queues/seek", seek).map(drop)
    }

    pub fn pause(&self, queue: &str) -> Result<(), String> {
        self.ask("player_queues/pause", json!({"queue_id": queue})).map(drop)
    }

    pub fn go_on(&self, queue: &str) -> Result<(), String> {
        self.ask("player_queues/play", json!({"queue_id": queue})).map(drop)
    }

    fn ask(&self, command: &str, args: Value) -> Result<Value, String> {
        let question = json!({"message_id": "1", "command": command, "args": args}).to_string();
        let answer = http::post_json(&self.address.at(API), &self.token, &question)
            .map_err(|problem| format!("Music Assistant: {command}: {problem}"))?;
        let json = serde_json::from_slice::<Value>(&answer.body);
        if answer.is_ok() {
            return json.map_err(|_| format!("Music Assistant: {command}: the answer is not JSON"));
        }
        if answer.status == "401" {
            return Err("Music Assistant refused the token".to_owned());
        }
        let details = json.ok().and_then(|json| Some(json["details"].as_str()?.to_owned()));
        let problem = details.unwrap_or_else(|| format!("{command}: error {}", answer.status));
        Err(format!("Music Assistant: {problem}"))
    }

    /// The picture the server shows for a playlist or radio station.
    pub fn cover(&self, item: &LibraryItem) -> Option<Vec<u8>> {
        self.picture(item.cover.as_deref())
    }

    fn picture(&self, id: Option<&str>) -> Option<Vec<u8>> {
        let id = id?;
        let path = format!("/imageproxy/{id}?size={COVER_SIZE}&fmt=jpeg");
        let answer = http::get(&self.address.at(&path)).ok()?;
        answer.is_ok().then_some(answer.body)
    }
}

impl LibraryItem {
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

fn ids_of(song: &Value) -> Vec<String> {
    let id = |mapping: &Value| Some(mapping["item_id"].as_str()?.to_owned());
    entries(&song["provider_mappings"]).filter_map(id).collect()
}

fn entries(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn is_smart(playlist: &Value) -> bool {
    entries(&playlist["provider_mappings"]).any(|mapping| mapping["provider_domain"] == SMART)
}

#[cfg(test)]
mod tests;
