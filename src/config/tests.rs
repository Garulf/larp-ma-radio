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
            "line 1: expected @server = http://address or @speaker = name",
            "line 2: expected @server = http://address or @speaker = name",
            "line 3: only http:// addresses work",
        ]
    );
}
