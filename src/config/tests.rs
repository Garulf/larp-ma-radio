// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn names(list: &StationList) -> Vec<&str> {
    list.stations.iter().map(|station| station.name.as_str()).collect()
}

#[test]
fn reads_names_and_addresses_in_order() {
    let list =
        parse("Jazz = http://192.0.2.10:8097/web_broadcast/jazz.mp3\nRock=http://ma.lan/rock.mp3");
    assert_eq!(names(&list), ["Jazz", "Rock"]);
    assert_eq!(list.stations[0].url.to_string(), "http://192.0.2.10:8097/web_broadcast/jazz.mp3");
    assert_eq!(list.problems, Vec::<String>::new());
}

#[test]
fn a_notepad_file_with_bom_crlf_comments_and_blank_lines_works() {
    let list = parse("\u{feff}# my stations\r\n\r\nJazz = http://ma.lan/jazz.mp3\r\n");
    assert_eq!(names(&list), ["Jazz"]);
    assert_eq!(list.problems, Vec::<String>::new());
}

#[test]
fn an_address_may_contain_an_equals_sign() {
    let list = parse("Jazz = http://ma.lan/jazz.mp3?bitrate=192");
    assert_eq!(list.stations[0].url.to_string(), "http://ma.lan/jazz.mp3?bitrate=192");
}

#[test]
fn a_bad_line_is_reported_and_the_good_ones_still_work() {
    let list = parse(
        "nonsense\nTv = https://ma.lan/tv.mp3\n = http://ma.lan/x\nJazz = http://ma.lan/jazz",
    );
    assert_eq!(names(&list), ["Jazz"]);
    assert_eq!(
        list.problems,
        [
            "line 1: expected Name = http://address",
            "line 2: only http:// addresses work",
            "line 3: the station has no name",
        ]
    );
}

#[test]
fn stations_past_the_limit_are_reported() {
    let text =
        (0..=MAX_STATIONS).map(|n| format!("S{n} = http://ma.lan/{n}\n")).collect::<String>();
    let list = parse(&text);
    assert_eq!(list.stations.len(), MAX_STATIONS);
    assert_eq!(list.problems, ["line 17: only the first 16 stations are used"]);
}

#[test]
fn settings_for_music_assistant_are_not_stations() {
    let list = parse(
        "@server = http://ma.lan:8095\nJazz = http://ma.lan/jazz.mp3\n@Playlists=http://ma.lan/gta.mp3\n@playlists = http://ma.lan/gta-2.mp3\n@podcasts = http://ma.lan/gta-podcasts.mp3",
    );
    assert_eq!(names(&list), ["Jazz"]);
    assert_eq!(list.server.unwrap().to_string(), "http://ma.lan:8095/");
    let playlists: Vec<_> = list.playlists.iter().map(ToString::to_string).collect();
    assert_eq!(playlists, ["http://ma.lan/gta.mp3", "http://ma.lan/gta-2.mp3"]);
    assert_eq!(list.podcasts.unwrap().to_string(), "http://ma.lan/gta-podcasts.mp3");
    assert_eq!(list.problems, Vec::<String>::new());
}

#[test]
fn an_unknown_setting_is_reported() {
    let list = parse("@servr = http://ma.lan:8095\n@server = nonsense");
    assert_eq!(
        list.problems,
        [
            "line 1: the settings are @server, @playlists and @podcasts",
            "line 2: only http:// addresses work",
        ]
    );
    assert_eq!((list.server, list.playlists), (None, vec![]));
}
