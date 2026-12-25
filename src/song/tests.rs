// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn read(text: &str) -> Option<(String, String)> {
    Song::from_stream(text, "Radio").map(|song| (song.title, song.artist))
}

fn song(title: &str, artist: &str) -> Option<(String, String)> {
    Some((title.to_owned(), artist.to_owned()))
}

#[test]
fn artist_and_title_are_told_apart() {
    assert_eq!(read("Travis Scott - SICKO MODE"), song("SICKO MODE", "Travis Scott"));
    assert_eq!(
        read("Metro Boomin & A$AP Rocky, Roisee - Am I Dreaming"),
        song("Am I Dreaming", "Metro Boomin & A$AP Rocky, Roisee"),
    );
}

#[test]
fn only_the_first_dash_with_spaces_parts_them() {
    assert_eq!(read("Jay-Z - Song - Live"), song("Song - Live", "Jay-Z"));
    assert_eq!(read("Anti-Hero"), song("Anti-Hero", ""));
}

#[test]
fn half_a_name_is_still_shown() {
    assert_eq!(read(" - Title"), song("Title", ""));
    assert_eq!(read("Artist - "), song("Artist", ""));
}

#[test]
fn the_stations_own_name_and_nothing_are_no_song() {
    for text in ["Radio", " radio ", "", "  ", " - "] {
        assert_eq!(read(text), None, "{text:?}");
    }
}

#[test]
fn the_games_text_codes_can_not_come_in() {
    assert_eq!(read("A~n~B - C~r~\nD\0E"), song("CrDE", "AnB"));
}

#[test]
fn long_names_are_cut_between_characters() {
    let (title, artist) = read(&format!("{} - {}", "é".repeat(300), "歌".repeat(300))).unwrap();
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
