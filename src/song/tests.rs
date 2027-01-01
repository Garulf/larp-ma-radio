// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn read(title: &str, artist: &str) -> Option<(String, String)> {
    Song::new(title, artist).map(|song| (song.title, song.artist))
}

fn song(title: &str, artist: &str) -> Option<(String, String)> {
    Some((title.to_owned(), artist.to_owned()))
}

#[test]
fn half_a_name_is_still_shown() {
    assert_eq!(read("SICKO MODE", "Travis Scott"), song("SICKO MODE", "Travis Scott"));
    assert_eq!(read("Title", ""), song("Title", ""));
    assert_eq!(read(" ", "Artist"), song("Artist", ""));
    assert_eq!(read(" ", ""), None);
}

#[test]
fn the_games_text_codes_can_not_come_in() {
    assert_eq!(read("C~r~\nD\0E", "A~n~B"), song("CrDE", "AnB"));
}

#[test]
fn long_names_are_cut_between_characters() {
    let (title, artist) = read(&"é".repeat(300), &"歌".repeat(300)).unwrap();
    for line in [title, artist] {
        assert_eq!(line.chars().count(), 100);
        assert!(line.ends_with('…') && line.len() < 512);
    }
}

#[test]
fn songs_after_each_other_never_share_a_label() {
    let mut labels = SongLabels::new(1000);
    let given: Vec<_> = (0..20).map(|_| labels.take_pair()).collect();
    for pair in given.windows(2) {
        let [(a, b), (c, d)] = pair else { unreachable!() };
        assert!(a != b && c != d && a != c && a != d && b != c && b != d);
    }
    let used = 1000..1000 + SongLabels::COUNT;
    assert!(given.iter().all(|(title, artist)| used.contains(title) && used.contains(artist)));
}

#[test]
fn what_a_radio_station_notes_about_its_jingles_is_no_song() {
    let jingle = r#"- text="WXYZ - TOH - (Gen/iHR/Preset)" song_spot="T" length="00:00:15""#;
    assert_eq!(read(jingle, ""), None);
    assert_eq!(read(jingle, "Pop FM"), None);
    assert_eq!(read(r#"text="WXYZ"#, ""), None);
}
