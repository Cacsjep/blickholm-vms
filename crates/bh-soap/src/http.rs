//! The little of HTTP/1.1 that a question to a camera needs, as text: one POST, and its answer read
//! from whatever carries it, with an upper end for everything.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::address::{Place, bracketed};
use crate::guard::MAX_ANSWER;

const MAX_HEAD: usize = 32 * 1024;
const MAX_CHUNK_LINE: usize = 1024;
/// Answers such as `100 Continue` that come before the real one.
const MAX_EARLY: usize = 4;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub reason: String,
    /// The values of all `WWW-Authenticate` headers.
    pub challenges: Vec<String>,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub enum HttpError {
    Io(io::Error),
    /// What came is not HTTP, or too large.
    Broken(String),
}

impl From<io::Error> for HttpError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Nothing in the arguments may hold a line end: `Place` and the typed host are checked, the
/// action is ours.
pub fn request(
    host: &str,
    place: &Place,
    action: &str,
    authorization: Option<&str>,
    body: &str,
) -> Vec<u8> {
    let (host, port, path) = (bracketed(host), place.port, &place.path);
    let authorization = authorization
        .map(|value| format!("Authorization: {value}\r\n"))
        .unwrap_or_default();
    format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: Blickholm-VMS\r\n\
         Content-Type: application/soap+xml; charset=utf-8; action=\"{action}\"\r\n\
         Content-Length: {}\r\n{authorization}Connection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

struct Head {
    reply: Reply,
    chunked: bool,
    length: Option<usize>,
}

pub async fn reply<R: AsyncRead + Unpin>(stream: &mut R) -> Result<Reply, HttpError> {
    let mut input = Input {
        stream,
        waiting: Vec::new(),
        at: 0,
    };
    for _ in 0..MAX_EARLY {
        let Head {
            mut reply,
            chunked,
            length,
        } = head(&input.head().await?).map_err(HttpError::Broken)?;
        if (100..200).contains(&reply.status) {
            continue;
        }
        if chunked {
            input.chunks(&mut reply.body).await?;
        } else if let Some(length) = length {
            input.exactly(length, &mut reply.body).await?;
        } else if reply.status != 204 {
            input.until_closed(&mut reply.body).await?;
        }
        return Ok(reply);
    }
    Err(HttpError::Broken("it never says its status".to_owned()))
}

fn head(bytes: &[u8]) -> Result<Head, String> {
    let text = String::from_utf8_lossy(bytes);
    // Some devices send an empty line first.
    let mut lines = text.trim_start().lines();
    let first = lines.next().unwrap_or_default();
    let mut words = first.splitn(3, ' ');
    let version = words.next().unwrap_or_default();
    let status = words.next().and_then(|status| status.parse().ok());
    let Some(status) = status.filter(|_| version.starts_with("HTTP/1.")) else {
        return Err(format!(
            "it is not HTTP but \"{}\"",
            first.chars().take(100).collect::<String>()
        ));
    };
    let mut head = Head {
        reply: Reply {
            status,
            reason: words.next().unwrap_or_default().trim().to_owned(),
            ..Reply::default()
        },
        chunked: false,
        length: None,
    };
    for (name, value) in headers(lines) {
        match name.as_str() {
            "content-length" => {
                let length = value
                    .parse()
                    .map_err(|_| "its length is no number".to_owned())?;
                head.length = Some(length);
            }
            "transfer-encoding" => head.chunked = value.to_ascii_lowercase().contains("chunked"),
            "content-encoding" if !value.eq_ignore_ascii_case("identity") => {
                return Err("it is compressed".to_owned());
            }
            "www-authenticate" => head.reply.challenges.push(value),
            "location" => head.reply.location = Some(value),
            _ => {}
        }
    }
    Ok(head)
}

/// Names in small letters. An old device may continue a value on the next line, behind a space.
fn headers<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    headers
}

/// Bytes that arrived and are not used yet, and the connection behind them.
struct Input<'a, R> {
    stream: &'a mut R,
    waiting: Vec<u8>,
    at: usize,
}

impl<R: AsyncRead + Unpin> Input<'_, R> {
    fn waiting(&self) -> &[u8] {
        self.waiting.get(self.at..).unwrap_or_default()
    }

    fn take(&mut self, count: usize) {
        self.at = self.at.saturating_add(count).min(self.waiting.len());
    }

    /// `false` when the device closed the connection.
    async fn more(&mut self) -> io::Result<bool> {
        self.waiting.drain(..self.at.min(self.waiting.len()));
        self.at = 0;
        let mut piece = [0_u8; 8192];
        let count = match self.stream.read(&mut piece).await {
            // Many devices end TLS without saying so. That an answer is whole shows by its
            // length, or by its XML.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            count => count?,
        };
        self.waiting
            .extend_from_slice(piece.get(..count).unwrap_or_default());
        Ok(count > 0)
    }

    /// One line without its end.
    async fn line(&mut self, limit: usize) -> Result<Vec<u8>, HttpError> {
        loop {
            let waiting = self.waiting();
            let end = waiting.iter().position(|byte| *byte == b'\n');
            if end.unwrap_or(waiting.len()) > limit {
                return Err(HttpError::Broken("one of its lines is too long".to_owned()));
            }
            if let Some(end) = end {
                let line = waiting.get(..end).unwrap_or_default();
                let line = line.strip_suffix(b"\r").unwrap_or(line).to_vec();
                self.take(end + 1);
                return Ok(line);
            }
            if !self.more().await? {
                return Err(cut().into());
            }
        }
    }

    /// Status line and headers, without the empty line behind them.
    async fn head(&mut self) -> Result<Vec<u8>, HttpError> {
        let mut head = Vec::new();
        loop {
            let line = self.line(MAX_HEAD.saturating_sub(head.len())).await?;
            if line.is_empty() && !head.is_empty() {
                return Ok(head);
            }
            head.extend_from_slice(&line);
            head.push(b'\n');
        }
    }

    async fn exactly(&mut self, count: usize, body: &mut Vec<u8>) -> Result<(), HttpError> {
        if count > MAX_ANSWER.saturating_sub(body.len()) {
            return Err(too_large());
        }
        let mut missing = count;
        loop {
            let waiting = self.waiting();
            let part = waiting.get(..missing).unwrap_or(waiting);
            let taken = part.len();
            body.extend_from_slice(part);
            self.take(taken);
            missing = missing.saturating_sub(taken);
            if missing == 0 {
                return Ok(());
            }
            if !self.more().await? {
                return Err(cut().into());
            }
        }
    }

    async fn chunks(&mut self, body: &mut Vec<u8>) -> Result<(), HttpError> {
        loop {
            let line = self.line(MAX_CHUNK_LINE).await?;
            let line = String::from_utf8_lossy(&line);
            let size = line.split(';').next().unwrap_or_default().trim();
            let size = usize::from_str_radix(size, 16)
                .map_err(|_| HttpError::Broken("the size of a part is no number".to_owned()))?;
            if size == 0 {
                // What may follow are headers, and the connection ends anyway.
                return Ok(());
            }
            self.exactly(size, body).await?;
            self.line(MAX_CHUNK_LINE).await?;
        }
    }

    async fn until_closed(&mut self, body: &mut Vec<u8>) -> Result<(), HttpError> {
        loop {
            body.extend_from_slice(self.waiting());
            self.take(usize::MAX);
            if body.len() > MAX_ANSWER {
                return Err(too_large());
            }
            if !self.more().await? {
                return Ok(());
            }
        }
    }
}

fn cut() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "the connection was closed before the answer was complete",
    )
}

fn too_large() -> HttpError {
    HttpError::Broken("it is larger than 2 MB".to_owned())
}
