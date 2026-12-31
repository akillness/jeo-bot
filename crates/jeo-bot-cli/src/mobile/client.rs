//! Requests to a program on this computer, and who it is that answers there.

use jeo_bot_orch::home_proof::{is_home_proof, question};
use jeo_bot_store::{random_hex, BotHome};
use serde_json::Value;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const CONNECT_LIMIT: Duration = Duration::from_millis(500);
/// How long a JeoBts may take to say that it is one.
const HEALTH_LIMIT: Duration = Duration::from_secs(2);
const MAX_REPLY: usize = 4 * 1024 * 1024;

pub(crate) struct Reply {
    pub(crate) status: u16,
    /// `null` if it is no JSON.
    pub(crate) body: Value,
}

/// Who answers on a port of this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    JeoBts,
    /// Says that it is JeoBts and knows nothing of a proof: JeoBts 0.0.4, or a program that only
    /// calls itself so.
    Older,
    Another,
    /// Somebody listens and says nothing, such as a JeoBts that is just ending.
    Silent,
    Nobody,
}

fn connect(port: u16) -> Result<TcpStream> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, CONNECT_LIMIT)
}

/// With a `home`, only a JeoBts that proves that it belongs there is `JeoBts`. Without one, the
/// name is enough.
pub(crate) fn who_answers(port: u16, home: Option<&BotHome>) -> Who {
    let Ok(stream) = connect(port) else {
        return Who::Nobody;
    };
    let Ok(nonce) = random_hex(32) else {
        return Who::Silent;
    };
    let reply = exchange(stream, "GET", &question(&nonce), &[], None, HEALTH_LIMIT);
    match reply {
        Ok(reply) if reply.status == 200 && reply.body["service"] == "jeo-bot" => {
            match (home, reply.body["proof"].as_str()) {
                (None, _) => Who::JeoBts,
                (_, None) => Who::Older,
                (Some(home), Some(said)) if is_home_proof(home, port, &nonce, said) => Who::JeoBts,
                // The one of another folder.
                _ => Who::Another,
            }
        }
        // Too many connections: that is what a JeoBts says too.
        Ok(reply) if reply.status == 503 => Who::Silent,
        Err(e) if e.kind() != ErrorKind::InvalidData => Who::Silent,
        _ => Who::Another,
    }
}

/// The answer for a file of the page, or `None` if there is none in time.
pub(super) fn page_status(port: u16) -> Option<u16> {
    let reply = request(port, "GET", "/sw.js", &[], None, HEALTH_LIMIT);
    reply.ok().map(|reply| reply.status)
}

/// One request, answered within `limit`.
pub(super) fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
    limit: Duration,
) -> Result<Reply> {
    exchange(connect(port)?, method, path, headers, body, limit)
}

fn exchange(
    mut stream: TcpStream,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
    limit: Duration,
) -> Result<Reply> {
    let end = Instant::now() + limit;
    let host = stream.peer_addr()?;
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    let body = body.map(Value::to_string);
    if let Some(body) = &body {
        let length = body.len();
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {length}\r\n"
        ));
    }
    request.push_str("\r\n");
    request.push_str(body.as_deref().unwrap_or_default());
    stream.set_write_timeout(Some(limit))?;
    stream.write_all(request.as_bytes())?;

    let mut reply = Vec::new();
    let mut part = [0; 8192];
    while reply.len() < MAX_REPLY {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut part)? {
            0 => break,
            n => reply.extend_from_slice(&part[..n]),
        }
    }
    let kind = match reply.is_empty() {
        true => ErrorKind::UnexpectedEof,
        false => ErrorKind::InvalidData,
    };
    parse(&reply).ok_or_else(|| Error::from(kind))
}

fn parse(reply: &[u8]) -> Option<Reply> {
    let end = reply.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&reply[..end]).ok()?;
    let (version, rest) = head.split_once(' ')?;
    if !version.starts_with("HTTP/1.") {
        return None;
    }
    Some(Reply {
        status: rest.get(..3)?.parse().ok()?,
        body: serde_json::from_slice(&reply[end + 4..]).unwrap_or_default(),
    })
}
