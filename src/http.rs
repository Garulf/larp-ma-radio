// SPDX-License-Identifier: GPL-3.0-or-later
//! Just enough HTTP to ask short questions on the local network.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::str::FromStr;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
/// Music Assistant only answers once a song plays, which can take a streaming service this long.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_HEAD: u64 = 16 * 1024;
const MAX_ANSWER: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    host: String,
    port: u16,
    path: String,
}

impl FromStr for Address {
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

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "http://{}{}", self.server(), self.path)
    }
}

impl Address {
    /// Another place on the same server.
    pub fn at(&self, path: &str) -> Self {
        Self { path: path.to_owned(), ..self.clone() }
    }

    /// Another service on the same machine.
    pub fn beside(&self, scheme: &str, port: u16, path: &str) -> String {
        let place = Self { port, ..self.at(path) };
        format!("{scheme}://{}{path}", place.server())
    }

    fn server(&self) -> String {
        let host =
            if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == 80 { host } else { format!("{host}:{}", self.port) }
    }
}

/// What a server answered. The body also tells the reason if it is not OK.
#[derive(Debug, PartialEq)]
pub struct Answer {
    /// Three digits.
    pub status: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn is_ok(&self) -> bool {
        self.status == "200"
    }
}

pub fn get(url: &Address) -> Result<Answer, String> {
    send(url, "GET", "", &[])
}

/// `token` must not have a line break in it.
pub fn post_json(url: &Address, token: &str, body: &str) -> Result<Answer, String> {
    let headers = format!(
        "Authorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    send(url, "POST", &headers, body.as_bytes())
}

/// Asks by HTTP/1.0, which keeps the server from chunking the answer.
fn send(url: &Address, method: &str, headers: &str, body: &[u8]) -> Result<Answer, String> {
    let mut connection = connect(url)?;
    let request = format!(
        "{method} {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: larp-ma-radio\r\n{headers}\r\n",
        url.path,
        url.server()
    );
    connection
        .set_read_timeout(Some(ANSWER_TIMEOUT))
        .and_then(|()| connection.set_write_timeout(Some(TIMEOUT)))
        .and_then(|()| connection.write_all(&[request.as_bytes(), body].concat()))
        .map_err(|error| error.to_string())?;
    read_answer(connection)
}

fn connect(url: &Address) -> Result<TcpStream, String> {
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

fn read_answer(connection: impl Read) -> Result<Answer, String> {
    let mut reader = BufReader::new(connection);
    let mut allowance = MAX_HEAD;
    let first = read_line(&mut reader, &mut allowance)?;
    let status = match first.split(' ').collect::<Vec<_>>()[..] {
        [protocol, status, ..] if protocol.starts_with("HTTP/") => status.to_owned(),
        _ => return Err("the server does not speak HTTP".to_owned()),
    };
    loop {
        let line = read_line(&mut reader, &mut allowance)?;
        if line.is_empty() {
            break;
        }
        let line = line.to_ascii_lowercase();
        if line.starts_with("transfer-encoding:") && line.ends_with("chunked") {
            return Err("the server insists on a chunked answer".to_owned());
        }
    }
    let mut body = Vec::new();
    reader.take(MAX_ANSWER).read_to_end(&mut body).map_err(|error| error.to_string())?;
    Ok(Answer { status, body })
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
