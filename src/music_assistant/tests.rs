// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const TOKEN: &str = "a.secret-token_1";

/// Answers every command the way `answer` says and keeps what it was asked.
struct FakeServer {
    server: Server,
    asked: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeServer {
    fn new(answer: impl Fn(&str, &Value) -> Result<Value, (u16, Value)> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let asked: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let record = Arc::clone(&asked);
        std::thread::spawn(move || {
            for mut connection in listener.incoming().flatten() {
                let mut reader = BufReader::new(connection.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    let start = head.len();
                    reader.read_line(&mut head).unwrap();
                    if let Some(value) = head[start..].strip_prefix("Content-Length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let answer = if head.starts_with("POST /api HTTP/1.0\r\n") {
                    assert!(head.contains(&format!("\r\nAuthorization: Bearer {TOKEN}\r\n")));
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let command = body["command"].as_str().unwrap().to_owned();
                    let answer = answer(&command, &body["args"]);
                    record.lock().unwrap().push((command, body["args"].clone()));
                    answer
                } else {
                    let path = head.split(' ').nth(1).unwrap();
                    record.lock().unwrap().push((path.to_owned(), Value::Null));
                    Ok(json!("picture"))
                };
                let answer = match answer {
                    Ok(value) => {
                        format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{value}")
                    }
                    Err((status, body)) => format!("HTTP/1.0 {status} Nope\r\n\r\n{body}"),
                };
                connection.write_all(answer.as_bytes()).unwrap();
            }
        });
        Self { server: Server::new(address, TOKEN).unwrap(), asked }
    }

    fn asked(&self, command: &str) -> Vec<Value> {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(name, _)| name == command).map(|(_, args)| args.clone()).collect()
    }
}

fn playlist(id: u32, name: &str, domain: &str) -> Value {
    json!({
        "name": name,
        "uri": format!("library://playlist/{id}"),
        "provider_mappings": [{"provider_domain": domain}],
        "metadata": {"images": [{"type": "thumb", "proxy_id": format!("cover{id}")}]},
    })
}

fn radio(id: u32, name: &str) -> Value {
    json!({"name": name, "uri": format!("library://radio/{id}")})
}

fn library(command: &str, args: &Value) -> Result<Value, (u16, Value)> {
    if command == RADIOS {
        return Ok(json!([radio(1, "Pop"), radio(2, "Rock")]));
    }
    let favorite = playlist(29, "Bass", "apple_music");
    let smart_favorite = playlist(60, "Liked", SMART);
    Ok(if args["favorite"] == json!(true) {
        json!([favorite, smart_favorite])
    } else {
        json!([
            favorite,
            playlist(4, "Other", "builtin"),
            playlist(58, "Void", SMART),
            smart_favorite
        ])
    })
}

#[test]
fn favorites_come_first_and_smart_playlists_are_always_in() {
    let playlists = FakeServer::new(library).server.lineup(&[]).unwrap();
    let names: Vec<_> = playlists.iter().map(|playlist| playlist.name.as_str()).collect();
    assert_eq!(names, ["Bass", "Liked", "Void"]);
    assert_eq!(playlists[2].uri, "library://playlist/58");
    assert_eq!(playlists[2].cover.as_deref(), Some("cover58"));
}

#[test]
fn chosen_playlists_are_the_only_ones_and_keep_their_order() {
    let fake = FakeServer::new(library);
    let chosen = [58, 999, 4].map(|id| format!("library://playlist/{id}"));
    let playlists = fake.server.lineup(&chosen).unwrap();
    let names: Vec<_> = playlists.iter().map(|playlist| playlist.name.as_str()).collect();
    assert_eq!(names, ["Void", "Other"]);
}

#[test]
fn radio_stations_take_their_place_among_the_playlists() {
    let fake = FakeServer::new(library);
    let chosen =
        ["radio/2", "playlist/58", "radio/7", "radio/1"].map(|id| format!("library://{id}"));
    let lineup = fake.server.lineup(&chosen).unwrap();
    let names: Vec<_> = lineup.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["Rock", "Void", "Pop"]);
}

#[test]
fn only_the_lists_that_are_needed_are_asked_for() {
    for (chosen, lists) in [("playlist/58", (1, 0)), ("radio/2", (0, 1))] {
        let fake = FakeServer::new(library);
        fake.server.lineup(&[format!("library://{chosen}")]).unwrap();
        assert_eq!((fake.asked(LIST).len(), fake.asked(RADIOS).len()), lists, "{chosen}");
    }
}

#[test]
fn a_playlist_without_a_cover_or_a_name_does_no_harm() {
    let bare =
        |_: &str, _: &Value| Ok(json!([{"name": "Bare", "uri": "a://b"}, {"uri": "c://d"}, 5]));
    let playlists = FakeServer::new(bare).server.lineup(&[]).unwrap();
    assert_eq!(playlists, [LibraryItem { name: "Bare".into(), uri: "a://b".into(), cover: None }]);
}

#[test]
fn covers_are_asked_for_by_their_own_name() {
    let fake = FakeServer::new(library);
    let playlists = fake.server.lineup(&[]).unwrap();
    assert_eq!(fake.server.cover(&playlists[0]).unwrap(), b"\"picture\"");
    assert_eq!(fake.asked("/imageproxy/cover29?size=512&fmt=jpeg").len(), 1);
}

#[test]
fn the_speaker_is_found_by_its_id() {
    let players = json!([
        {"player_id": "tv", "protocols": []},
        {"player_id": "pl1", "protocols": [{"protocol_id": "other"}, {"protocol_id": "key"}]},
    ]);
    let fake = FakeServer::new(move |_, _| Ok(players.clone()));
    assert_eq!(fake.server.queue_of("key").unwrap(), "pl1");
    let problem = fake.server.queue_of("nobody").unwrap_err();
    assert_eq!(problem, "Music Assistant does not list the speaker");
}

#[test]
fn a_queue_holds_its_playlist_or_else_the_one_thing_in_it() {
    let episode = json!({"media_item": {"uri": "pod://1"}});
    let queue = move |state: &str, sources: Value| json!({"state": state, "sources": sources, "current_item": episode});
    let ask = |answer: Value| {
        FakeServer::new(move |_, _| Ok(answer.clone())).server.queue("pl1".to_owned()).unwrap()
    };
    let holds = |is_playing, uri: Option<&str>| Queue {
        id: "pl1".to_owned(),
        is_playing,
        is_over: uri.is_none(),
        holds: uri.map(str::to_owned),
        song_ids: Vec::new(),
        length: 0,
    };
    let playlist = json!([{"uri": "library://playlist/58"}]);
    assert_eq!(ask(queue("playing", playlist)), holds(true, Some("library://playlist/58")));
    assert_eq!(ask(queue("paused", json!([]))), holds(false, Some("pod://1")));
    assert_eq!(ask(json!({"state": "idle", "sources": []})), holds(false, None));
}

#[test]
fn refusals_give_the_reason_and_never_the_token() {
    let fake = FakeServer::new(|_, _| Err((404, json!({"details": "No such song."}))));
    let problem = fake.server.play("pl1", "a").unwrap_err();
    assert_eq!(problem, "Music Assistant: No such song.");
    let problem = FakeServer::new(|_, _| Err((500, json!(1)))).server.lineup(&[]).unwrap_err();
    assert_eq!(problem, format!("Music Assistant: {LIST}: error 500"));
    let problem = FakeServer::new(|_, _| Err((401, json!(1)))).server.lineup(&[]).unwrap_err();
    assert_eq!(problem, "Music Assistant refused the token");
}

#[test]
fn the_start_of_an_episode_is_its_first_second() {
    let fake = FakeServer::new(|_, _| Ok(Value::Null));
    fake.server.seek("pl1", 0.0).unwrap();
    fake.server.seek("pl1", 90.7).unwrap();
    let seek = |position: u32| json!({"queue_id": "pl1", "position": position});
    assert_eq!(fake.asked("player_queues/seek"), [seek(1), seek(90)]);
}

#[test]
fn a_token_file_may_end_in_a_line_break_but_must_hold_one_token() {
    let new = |token: &str| Server::new("http://ma.lan".parse().unwrap(), token);
    assert_eq!(new("\u{feff}abc.def\r\n").ok().unwrap().token, "abc.def");
    assert!(new(" \n").is_err());
    assert!(new("abc\r\nX-Other: 1").is_err());
}

fn podcast_library(command: &str, args: &Value) -> Result<Value, (u16, Value)> {
    let podcast = |id: u32, name: &str| {
        json!({
            "item_id": id.to_string(),
            "provider": "library",
            "name": name,
            "uri": format!("library://podcast/{id}"),
            "metadata": {"images": [{"type": "thumb", "proxy_id": format!("cover{id}")}]},
        })
    };
    let episode = |name: &str, resume: u32, played: bool| {
        json!({
            "name": name,
            "uri": format!("pod://{}/{name}", args["item_id"].as_str().unwrap()),
            "duration": 1800.5,
            "resume_position_ms": resume,
            "fully_played": played,
        })
    };
    Ok(match (command, args["item_id"].as_str()) {
        (PODCASTS, _) => json!([podcast(1, "Bytes"), podcast(2, "Empty"), podcast(3, "News")]),
        (EPISODES, Some("1")) => {
            json!([episode("Two", 1_031_000, false), episode("One", 900_000, true)])
        }
        (EPISODES, Some("3")) => json!([episode("Two", 0, false), {"name": "No address"}]),
        _ => json!([]),
    })
}

#[test]
fn podcasts_come_with_their_latest_episodes_and_covers() {
    let fake = FakeServer::new(podcast_library);
    let shows = fake.server.podcasts().unwrap();
    let names: Vec<_> = shows.iter().map(|show| show.name.as_str()).collect();
    assert_eq!(names, ["Bytes", "News"]);
    assert_eq!(shows[0].cover.as_deref(), Some(b"\"picture\"".as_slice()));
    let episodes: Vec<_> = shows[0]
        .episodes
        .iter()
        .map(|episode| (episode.title.as_str(), episode.length, episode.resume))
        .collect();
    assert_eq!(episodes, [("Two", 1800.5, 1031.0), ("One", 1800.5, 0.0)]);
    assert_eq!(shows[1].episodes.len(), 1);
    assert_eq!(fake.asked(PODCASTS), [json!({"favorite": true, "limit": MOST_SHOWS})]);
}

#[test]
fn shows_and_episodes_keep_their_numbers_from_one_start_to_the_next() {
    let shows = || FakeServer::new(podcast_library).server.podcasts().unwrap();
    let shows = [shows(), shows()];
    assert_eq!(shows[0], shows[1]);
    let numbers: std::collections::HashSet<_> = shows[0]
        .iter()
        .flat_map(|show| show.episodes.iter().map(|episode| episode.track_list).chain([show.key]))
        .collect();
    assert_eq!(numbers.len(), 5);
}

#[test]
fn a_song_of_a_queue_is_known_by_what_the_services_call_it() {
    let song = json!({
        "uri": "library://track/3",
        "provider_mappings": [{"item_id": "abc"}, {"item_id": "xyz"}],
    });
    let ask = |sources: Value| {
        let item = json!({"media_item": song});
        let queue =
            json!({"state": "playing", "items": 60, "sources": sources, "current_item": item});
        FakeServer::new(move |_, _| Ok(queue.clone())).server.queue("pl1".to_owned()).unwrap()
    };
    let queue = ask(json!([]));
    assert_eq!((queue.song_ids, queue.length), (vec!["abc".to_owned(), "xyz".to_owned()], 60));
    let filled_by_the_player = ask(json!([{"uri": "library://playlist/58"}]));
    assert!(filled_by_the_player.song_ids.is_empty());
}

#[test]
fn a_playlist_has_the_songs_that_can_be_played() {
    let song = |id: &str, playable: bool| json!({"is_playable": playable, "duration": 200, "provider_mappings": [{"item_id": id}]});
    let songs = json!([song("a", true), song("gone", false), {"name": "No length"}]);
    let fake = FakeServer::new(move |_, _| Ok(songs.clone()));
    let tracks = fake.server.songs("library://playlist/58").unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!((&tracks[0].ids[..], tracks[0].seconds), (&["a".to_owned()][..], 200.0));
    assert_eq!(tracks[0].entry, song("a", true));
    assert_eq!(tracks[1].seconds, 0.0);
    let asked = json!({"item_id": "58", "provider_instance_id_or_domain": "library"});
    assert_eq!(fake.asked("music/playlists/playlist_tracks"), [asked]);
    assert!(fake.server.songs("nonsense").is_err());
}

#[test]
fn a_queue_is_filled_without_starting_it() {
    let fake = FakeServer::new(|_, _| Ok(Value::Null));
    fake.server.fill("pl1", vec![json!({"name": "A"})]).unwrap();
    fake.server.start("pl1", 0, 73).unwrap();
    assert_eq!(fake.asked("player_queues/clear").len(), 1);
    let filled =
        json!({"queue_id": "pl1", "media": [{"name": "A"}], "option": "add", "shuffle": false});
    assert_eq!(fake.asked("player_queues/play_media"), [filled]);
    let started = json!({"queue_id": "pl1", "index": 0, "seek_position": 73});
    assert_eq!(fake.asked("player_queues/play_index"), [started]);
}
