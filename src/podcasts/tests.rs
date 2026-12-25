// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn an_address_always_gets_the_same_number() {
    let numbers = ["podcast_episode/a", "podcast_episode/b"].map(|uri| {
        assert_eq!(Numbers::default().number(uri), Numbers::default().number(uri));
        Numbers::default().number(uri)
    });
    assert_ne!(numbers[0], numbers[1]);
}

#[test]
fn a_number_is_given_only_once() {
    let mut numbers = Numbers::default();
    let first = numbers.number("the same");
    assert_eq!(numbers.number("the same"), first + 1);
}
