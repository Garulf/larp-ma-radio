// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn url(text: &str) -> StreamUrl {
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
    let error = |text: &str| text.parse::<StreamUrl>().unwrap_err();
    assert_eq!(error("https://ma.lan/a"), "only http:// addresses work");
    assert_eq!(error("ma.lan/a"), "only http:// addresses work");
    assert_eq!(error("http:///a"), "the address has no server name");
    assert_eq!(error("http://ma.lan:99999/a"), "the port is not a number up to 65535");
    assert_eq!(error("http://ma.lan/a b\r\nX: y"), "the address has a space or control character");
}

fn head(text: &str) -> Result<Stream<&[u8]>, String> {
    read_head(text.as_bytes())
}

#[test]
fn the_body_starts_right_after_the_head() {
    let mut stream =
        head("HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nICY-MetaInt: 16384\r\n\r\nID3")
            .unwrap();
    assert_eq!(stream.title_interval, Some(16384));
    let mut body = String::new();
    stream.body.read_to_string(&mut body).unwrap();
    assert_eq!(body, "ID3");
}

#[test]
fn a_shoutcast_answer_without_titles_is_accepted() {
    assert_eq!(head("ICY 200 OK\r\nicy-name: x\r\n\r\n").unwrap().title_interval, None);
}

#[test]
fn answers_that_are_not_an_mp3_stream_are_refused() {
    let refusal = |text: &str| head(text).unwrap_err();
    assert_eq!(refusal("HTTP/1.1 404 Not Found\r\n\r\n"), "the server answered 404 Not Found");
    assert_eq!(
        refusal("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"),
        "the server insists on a chunked answer"
    );
    assert_eq!(refusal(""), "the server closed the connection");
    assert_eq!(refusal("SSH-2.0-OpenSSH\r\n"), "the server does not speak HTTP");
}

#[test]
fn an_endless_head_is_refused() {
    let head = std::io::Read::chain(&b"HTTP/1.1 200 OK\r\n"[..], std::io::repeat(b'a'));
    assert_eq!(read_head(head).unwrap_err(), "the server's answer has no end");
}

#[test]
fn a_web_page_is_not_a_station() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let page = url(&format!("http://{}/", listener.local_addr().unwrap()));
    std::thread::spawn(move || {
        let mut connection = listener.accept().unwrap().0;
        connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n").unwrap();
        let _ = connection.read_to_end(&mut Vec::new());
    });
    assert_eq!(open(&page).unwrap_err(), "the address is text/html, not an MP3 stream");
}

#[test]
fn an_address_leads_to_other_places_on_its_server() {
    let station = url("http://ma.lan:8097/web_broadcast/gta.v2.mp3?x=1");
    assert_eq!(station.file_stem(), "gta.v2");
    assert_eq!(url("http://ma.lan").file_stem(), "");
    assert_eq!(station.at("/api").to_string(), "http://ma.lan:8097/api");
}
