// SPDX-License-Identifier: GPL-3.0-or-later
//! Just enough HTTP to listen to a radio stream and ask short questions on the local network.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::str::FromStr;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HEAD: u64 = 16 * 1024;
const MAX_ANSWER: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamUrl {
    host: String,
    port: u16,
    path: String,
}

impl FromStr for StreamUrl {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("the address has a space or control character");
        }
        let rest = match text.split_at_checked(7) {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http://") => rest,
            _ => return Err("only http:// addresses work"),
        };
        let (server, path) = match rest.find('/') {
            Some(slash) => rest.split_at(slash),
            None => (rest, "/"),
        };
        let (host, port) = match server.rsplit_once(':') {
            Some((host, port)) if !port.ends_with(']') => {
                (host, port.parse().map_err(|_| "the port is not a number up to 65535")?)
            }
            _ => (server, 80),
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() {
            return Err("the address has no server name");
        }
        Ok(Self { host: host.to_owned(), port, path: path.to_owned() })
    }
}

impl fmt::Display for StreamUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "http://{}{}", self.server(), self.path)
    }
}

impl StreamUrl {
    /// Another place on the same server.
    pub fn at(&self, path: &str) -> Self {
        Self { path: path.to_owned(), ..self.clone() }
    }

    /// The last part of the path, without its ending.
    pub fn file_stem(&self) -> &str {
        let path = self.path.split(['?', '#']).next().unwrap_or_default();
        let file = path.rsplit('/').next().unwrap_or_default();
        file.rsplit_once('.').map_or(file, |(stem, _)| stem)
    }

    fn server(&self) -> String {
        let host =
            if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == 80 { host } else { format!("{host}:{}", self.port) }
    }
}

#[derive(Debug)]
pub struct Stream<R> {
    /// Audio bytes between two song titles, when the server sends titles.
    pub title_interval: Option<usize>,
    content_type: Option<String>,
    pub body: BufReader<R>,
}

/// Connects and reads the answer's head. HTTP/1.0 keeps the server from chunking the audio.
pub fn open(url: &StreamUrl) -> Result<Stream<TcpStream>, String> {
    let stream = send(url, "GET", "Icy-MetaData: 1\r\n", &[], TIMEOUT)?;
    match &stream.content_type {
        Some(kind) if kind.starts_with("text/") => {
            Err(format!("the address is {kind}, not an MP3 stream"))
        }
        _ => Ok(stream),
    }
}

pub fn get(url: &StreamUrl) -> Result<Vec<u8>, String> {
    read_answer(send(url, "GET", "", &[], ANSWER_TIMEOUT)?)
}

/// `token` must not have a line break in it.
pub fn post_json(url: &StreamUrl, token: &str, body: &str) -> Result<Vec<u8>, String> {
    let headers = format!(
        "Authorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    read_answer(send(url, "POST", &headers, body.as_bytes(), ANSWER_TIMEOUT)?)
}

fn read_answer(answer: Stream<TcpStream>) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    answer.body.take(MAX_ANSWER).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn send(
    url: &StreamUrl,
    method: &str,
    headers: &str,
    body: &[u8],
    patience: Duration,
) -> Result<Stream<TcpStream>, String> {
    let mut connection = connect(url)?;
    let request = format!(
        "{method} {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: larp-ma-radio\r\n{headers}\r\n",
        url.path,
        url.server()
    );
    connection
        .set_read_timeout(Some(patience))
        .and_then(|()| connection.set_write_timeout(Some(TIMEOUT)))
        .and_then(|()| connection.write_all(&[request.as_bytes(), body].concat()))
        .map_err(|error| error.to_string())?;
    read_head(connection)
}

fn connect(url: &StreamUrl) -> Result<TcpStream, String> {
    let addresses = (url.host.as_str(), url.port).to_socket_addrs().map_err(|e| e.to_string())?;
    let mut problem = "the server name has no address".to_owned();
    for address in addresses {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(connection) => return Ok(connection),
            Err(error) => problem = error.to_string(),
        }
    }
    Err(problem)
}

fn read_head<R: Read>(connection: R) -> Result<Stream<R>, String> {
    let mut body = BufReader::new(connection);
    let mut allowance = MAX_HEAD;
    let status = read_line(&mut body, &mut allowance)?;
    let (protocol, answer) = status.split_once(' ').unwrap_or((&status, ""));
    if !protocol.starts_with("HTTP/") && protocol != "ICY" {
        return Err("the server does not speak HTTP".to_owned());
    }
    if answer.split(' ').next() != Some("200") {
        return Err(format!("the server answered {answer}"));
    }

    let (mut title_interval, mut content_type) = (None, None);
    loop {
        let line = read_line(&mut body, &mut allowance)?;
        if line.is_empty() {
            return Ok(Stream { title_interval, content_type, body });
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "icy-metaint" => title_interval = value.parse().ok(),
            "transfer-encoding" if value.eq_ignore_ascii_case("chunked") => {
                return Err("the server insists on a chunked answer".to_owned());
            }
            "content-type" => content_type = Some(value.to_owned()),
            _ => {}
        }
    }
}

fn read_line(body: &mut impl BufRead, allowance: &mut u64) -> Result<String, String> {
    let mut line = Vec::new();
    let read = body
        .by_ref()
        .take(*allowance)
        .read_until(b'\n', &mut line)
        .map_err(|error| error.to_string())?;
    *allowance -= read as u64;
    if *allowance == 0 {
        return Err("the server's answer has no end".to_owned());
    }
    if line.last() != Some(&b'\n') {
        return Err("the server closed the connection".to_owned());
    }
    Ok(String::from_utf8_lossy(&line).trim_end().to_owned())
}

#[cfg(test)]
mod tests;
