// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn url(text: &str) -> Address {
    text.parse().unwrap()
}

#[test]
fn splits_an_address() {
    let parsed = url("http://192.0.2.10:8097/web_broadcast/jazz.mp3");
    assert_eq!((parsed.host.as_str(), parsed.port), ("192.0.2.10", 8097));
    assert_eq!(parsed.path, "/web_broadcast/jazz.mp3");
}

#[test]
fn port_and_path_have_defaults() {
    let parsed = url("HTTP://ma.lan");
    assert_eq!((parsed.host.as_str(), parsed.port, parsed.path.as_str()), ("ma.lan", 80, "/"));
}

#[test]
fn an_ipv6_address_loses_its_brackets_only_inside() {
    let parsed = url("http://[fd00::2]:8097/a");
    assert_eq!((parsed.host.as_str(), parsed.port), ("fd00::2", 8097));
    assert_eq!(parsed.to_string(), "http://[fd00::2]:8097/a");
    assert_eq!(url("http://[fd00::2]/a").port, 80);
}

#[test]
fn unusable_addresses_say_why() {
    let error = |text: &str| text.parse::<Address>().unwrap_err();
    assert_eq!(error("https://ma.lan/a"), "only http:// addresses work");
    assert_eq!(error("ma.lan/a"), "only http:// addresses work");
    assert_eq!(error("http:///a"), "the address has no server name");
    assert_eq!(error("http://ma.lan:99999/a"), "the port is not a number up to 65535");
    assert_eq!(error("http://ma.lan/a b\r\nX: y"), "the address has a space or control character");
}

fn read(text: &str) -> Result<Answer, String> {
    read_answer(text.as_bytes())
}

#[test]
fn the_body_starts_right_after_the_head() {
    let answer = read("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\nbody").unwrap();
    assert!(answer.is_ok());
    assert_eq!(answer.body, b"body");
}

#[test]
fn a_refusal_keeps_its_reason() {
    let answer = read("HTTP/1.1 404 Not Found\r\n\r\nno such song").unwrap();
    assert_eq!(answer, Answer { status: "404".to_owned(), body: b"no such song".to_vec() });
    assert!(!answer.is_ok());
}

#[test]
fn what_is_no_plain_answer_is_refused() {
    let refusal = |text: &str| read(text).unwrap_err();
    assert_eq!(
        refusal("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n"),
        "the server insists on a chunked answer"
    );
    assert_eq!(refusal(""), "the server closed the connection");
    assert_eq!(refusal("SSH-2.0-OpenSSH\r\n"), "the server does not speak HTTP");
}

#[test]
fn an_endless_head_is_refused() {
    let head = std::io::Read::chain(&b"HTTP/1.1 200 OK\r\n"[..], std::io::repeat(b'a'));
    assert_eq!(read_answer(head).unwrap_err(), "the server's answer has no end");
}

#[test]
fn an_address_leads_to_other_places_on_its_server() {
    let server = url("http://ma.lan:8095/a");
    assert_eq!(server.at("/api").to_string(), "http://ma.lan:8095/api");
    assert_eq!(server.beside("ws", 8927, "/sendspin"), "ws://ma.lan:8927/sendspin");
    assert_eq!(url("http://[fd00::2]").beside("ws", 1, "/"), "ws://[fd00::2]:1/");
}
