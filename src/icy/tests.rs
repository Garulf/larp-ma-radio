// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn block(text: &str) -> Vec<u8> {
    let padded = text.len().next_multiple_of(16);
    let mut block = vec![(padded / 16) as u8];
    block.extend(text.as_bytes());
    block.resize(padded + 1, 0);
    block
}

/// Gives one byte at a time, the worst a network can do.
struct Trickle<'a>(&'a [u8]);

impl Read for Trickle<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.0.len().min(out.len()).min(1);
        out[..count].copy_from_slice(&self.0[..count]);
        self.0 = &self.0[count..];
        Ok(count)
    }
}

#[test]
fn titles_are_removed_from_the_audio() {
    let mut bytes = b"abcd".to_vec();
    bytes.extend(block("StreamTitle='Miles Davis - So What';"));
    bytes.extend(b"efgh\0ij");
    let mut reader = TitleReader::new(Trickle(&bytes), Some(4));
    let mut audio = Vec::new();
    reader.read_to_end(&mut audio).unwrap();
    assert_eq!(audio, b"abcdefghij");
    assert_eq!(reader.take_title().as_deref(), Some("Miles Davis - So What"));
    assert_eq!(reader.take_title(), None);
}

#[test]
fn a_title_may_contain_quotes_and_other_alphabets() {
    let mut bytes = b"a".to_vec();
    bytes.extend(block("StreamTitle='Björk - It's Oh So Quiet';StreamUrl='';"));
    let mut reader = TitleReader::new(&bytes[..], Some(1));
    reader.read_to_end(&mut Vec::new()).unwrap();
    assert_eq!(reader.take_title().as_deref(), Some("Björk - It's Oh So Quiet"));
}

#[test]
fn a_stream_without_titles_passes_through() {
    let mut audio = Vec::new();
    TitleReader::new(&b"abc"[..], None).read_to_end(&mut audio).unwrap();
    assert_eq!(audio, b"abc");
}

#[test]
fn a_connection_lost_inside_a_title_is_an_error() {
    let mut reader = TitleReader::new(&b"ab\x02Stream"[..], Some(2));
    let error = reader.read_to_end(&mut Vec::new()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}
