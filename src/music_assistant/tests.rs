// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

const TOKEN: &str = "a.secret-token_1";

/// Answers every command the way `answer` says and keeps what it was asked.
struct FakeServer {
    server: Server,
    asked: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeServer {
    fn new(answer: impl Fn(&str, &Value) -> Result<Value, u16> + Send + 'static) -> Self {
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
                    Err(status) => format!("HTTP/1.0 {status} Nope\r\n\r\n"),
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

    fn jukebox(&self) -> Jukebox {
        Jukebox::new(
            self.server.clone(),
            "http://ma.lan:8097/web_broadcast/gta.mp3".parse().unwrap(),
        )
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

fn library(_: &str, args: &Value) -> Result<Value, u16> {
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

fn broadcasting(command: &str, _: &Value) -> Result<Value, u16> {
    let station = |id: &str, name: &str| {
        json!({
            "player_id": id,
            "provider": "web_broadcast",
            "protocols": [{"protocol_id": format!("web_broadcast_{name}")}],
        })
    };
    Ok(match command {
        "players/all" => json!([
            {"player_id": "tv", "provider": "cast", "protocols": []},
            station("pl1", "radio"),
            station("pl2", "gta"),
        ]),
        _ => Value::Null,
    })
}

const ALWAYS: fn() -> bool = || true;

#[test]
fn favorites_come_first_and_smart_playlists_are_always_in() {
    let playlists = FakeServer::new(library).server.playlists().unwrap();
    let names: Vec<_> = playlists.iter().map(|playlist| playlist.name.as_str()).collect();
    assert_eq!(names, ["Bass", "Liked", "Void"]);
    assert_eq!(playlists[2].uri, "library://playlist/58");
    assert_eq!(playlists[2].cover.as_deref(), Some("cover58"));
}

#[test]
fn a_playlist_without_a_cover_or_a_name_does_no_harm() {
    let bare =
        |_: &str, _: &Value| Ok(json!([{"name": "Bare", "uri": "a://b"}, {"uri": "c://d"}, 5]));
    let playlists = FakeServer::new(bare).server.playlists().unwrap();
    assert_eq!(playlists, [Playlist { name: "Bare".into(), uri: "a://b".into(), cover: None }]);
}

#[test]
fn covers_are_asked_for_by_their_own_name() {
    let fake = FakeServer::new(library);
    let playlists = fake.server.playlists().unwrap();
    assert_eq!(fake.server.cover(&playlists[0]).unwrap(), b"\"picture\"");
    assert_eq!(fake.asked("/imageproxy/cover29?size=512&fmt=jpeg").len(), 1);
}

#[test]
fn putting_a_playlist_on_replaces_what_its_own_station_plays() {
    let fake = FakeServer::new(broadcasting);
    fake.jukebox().put_on("library://playlist/58", ALWAYS).unwrap();
    let expected = json!({
        "queue_id": "pl2", "media": "library://playlist/58", "option": "replace", "shuffle": true,
    });
    assert_eq!(fake.asked("player_queues/play_media"), [expected]);
    let repeat = json!({"queue_id": "pl2", "repeat_mode": "all"});
    assert_eq!(fake.asked("player_queues/repeat"), [repeat]);
}

#[test]
fn coming_back_to_the_same_playlist_does_not_start_it_over() {
    let fake = FakeServer::new(broadcasting);
    let jukebox = fake.jukebox();
    for uri in ["a", "a", "b", "a"] {
        jukebox.put_on(uri, ALWAYS).unwrap();
    }
    let started: Vec<_> =
        fake.asked("player_queues/play_media").iter().map(|args| args["media"].clone()).collect();
    assert_eq!(started, ["a", "b", "a"]);
    assert_eq!(fake.asked("players/all").len(), 1);
}

#[test]
fn a_playlist_nobody_waits_for_any_more_is_not_put_on() {
    let fake = FakeServer::new(broadcasting);
    fake.jukebox().put_on("a", || false).unwrap();
    assert_eq!(fake.asked("player_queues/play_media").len(), 0);
}

#[test]
fn a_failed_start_is_tried_again_and_says_why_without_the_token() {
    let fake = FakeServer::new(|command, args| match command {
        "player_queues/play_media" => Err(500),
        _ => broadcasting(command, args),
    });
    let jukebox = fake.jukebox();
    for _ in 0..2 {
        let problem = jukebox.put_on("a", ALWAYS).unwrap_err();
        assert_eq!(
            problem,
            "Music Assistant: player_queues/play_media: the server answered 500 Nope"
        );
    }
    assert_eq!(fake.asked("player_queues/play_media").len(), 2);
}

#[test]
fn a_missing_station_and_a_refused_token_are_named() {
    let fake = FakeServer::new(|_, _| Ok(json!([])));
    let problem = fake.jukebox().put_on("a", ALWAYS).unwrap_err();
    assert_eq!(
        problem,
        "Music Assistant has no Web Broadcast station at http://ma.lan:8097/web_broadcast/gta.mp3"
    );
    let problem = FakeServer::new(|_, _| Err(401)).server.playlists().unwrap_err();
    assert_eq!(problem, "Music Assistant refused the token");
}

#[test]
fn a_token_file_may_end_in_a_line_break_but_must_hold_one_token() {
    let new = |token: &str| Server::new("http://ma.lan".parse().unwrap(), token);
    assert_eq!(new("\u{feff}abc.def\r\n").ok().unwrap().token, "abc.def");
    assert!(new(" \n").is_err());
    assert!(new("abc\r\nX-Other: 1").is_err());
}
