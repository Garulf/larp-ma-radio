// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn a_notepad_file_with_bom_crlf_comments_and_blank_lines_works() {
    let config = parse("\u{feff}# mine\r\n\r\n@Server=http://ma.lan:8095\r\n@speaker = Car \r\n");
    assert_eq!(config.server.unwrap().to_string(), "http://ma.lan:8095/");
    assert_eq!(config.speaker, "Car");
    assert_eq!(config.problems, Vec::<String>::new());
}

#[test]
fn the_speaker_has_a_name_of_its_own() {
    let config = parse("@server = http://ma.lan:8095\n@speaker =");
    assert_eq!((&*config.speaker, config.problems.len()), ("GTA VI", 1));
}

#[test]
fn a_bad_line_is_reported_and_the_good_ones_still_work() {
    let config = parse(
        "nonsense\nRadio = http://ma.lan/a.mp3\n@server = https://ma.lan\n@server = http://ma.lan",
    );
    assert_eq!(config.server.unwrap().to_string(), "http://ma.lan/");
    assert_eq!(
        config.problems,
        [
            "line 1: expected @server = http://address, @speaker = name, @playlist = link or @radio = link",
            "line 2: expected @server = http://address, @speaker = name, @playlist = link or @radio = link",
            "line 3: only http:// addresses work",
        ]
    );
}

#[test]
fn playlists_are_chosen_by_the_link_the_browser_shows() {
    let config = parse(
        "@playlist = https://ma.lan/#/playlists/library/45\n@playlist = 7\n\
         @playlist = library://playlist/55/\n@playlist = https://ma.lan/#/playlists/library/8?a=/b\n\
         @playlist = 45",
    );
    let numbers = [45, 7, 55, 8].map(|number| format!("library://playlist/{number}"));
    assert_eq!((config.stations, config.problems), (numbers.to_vec(), Vec::new()));
}

#[test]
fn a_link_to_anything_else_is_no_playlist() {
    for link in
        ["", "https://ma.lan/#/albums/library/45", "https://ma.lan/#/playlists/library/", "a45"]
    {
        let config = parse(&format!("@playlist = {link}"));
        assert_eq!(config.stations, Vec::<String>::new(), "{link}");
        assert_eq!(config.problems, ["line 1: expected the link of a library playlist"]);
    }
}

#[test]
fn radio_stations_and_playlists_share_one_order() {
    let config = parse(
        "@radio = https://ma.lan/#/radios/library/2\n@playlist = 2\n@Radio = library://radio/1\n\
         @radio = 2",
    );
    let expected = ["library://radio/2", "library://playlist/2", "library://radio/1"];
    assert_eq!(config.stations, expected);
    assert_eq!(config.problems, Vec::<String>::new());
}

#[test]
fn a_link_of_the_other_kind_is_refused() {
    let config = parse(
        "@radio = https://ma.lan/#/playlists/library/2\n@playlist = library://radio/2\n\
         @radio = https://radio.example.org/live.mp3",
    );
    assert_eq!(config.stations, Vec::<String>::new());
    let problems = [
        "line 1: expected the link of a library radio station",
        "line 2: expected the link of a library playlist",
        "line 3: expected the link of a library radio station",
    ];
    assert_eq!(config.problems, problems);
}
