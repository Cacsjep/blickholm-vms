//! A camera of the simplest kind on this computer, told how to behave.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_driver::{DigestSession, Login, offers};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{interval, sleep};

use crate::base64;
use crate::message::packet;
use crate::testing::{H264_PPS, h264_sps, rtp};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    Works,
    Refused,
    /// The connection ends with it.
    Closes,
    /// It works, and soon after the camera ends the connection.
    ClosesLater,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sends {
    /// A key frame, four others, and so on.
    KeyFrames,
    /// A key frame only when it is asked for one.
    OnRequest,
    /// One key frame and then nothing.
    One,
    Nothing,
}

#[derive(Clone, Copy)]
pub struct Script {
    pub challenge: Option<&'static str>,
    pub public: &'static str,
    pub pause: Pause,
    pub sends: Sends,
    pub timeout: u32,
    /// Answers in place of the usual ones: method and status line.
    pub refuses: Option<(&'static str, &'static str)>,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            challenge: None,
            public: "OPTIONS, DESCRIBE, SETUP, PLAY, PAUSE, TEARDOWN, GET_PARAMETER",
            pause: Pause::Works,
            sends: Sends::KeyFrames,
            timeout: 60,
            refuses: None,
        }
    }
}

pub fn login() -> Login {
    Login {
        user: "vms".to_owned(),
        password: "hunter2".to_owned(),
    }
}

type Seen = Arc<Mutex<Vec<String>>>;

pub struct Camera {
    pub port: u16,
    seen: Seen,
    task: JoinHandle<()>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Camera {
    pub async fn new(script: Script) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Seen::default();
        let log = Arc::clone(&seen);
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                connections.spawn(serve(stream, script, Arc::clone(&log)));
            }
        });
        Self { port, seen, task }
    }

    /// The methods asked for, and `RR` or `PLI` for a packet.
    pub fn methods(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .map(|text| text.split(' ').next().unwrap().to_owned())
            .collect()
    }

    pub fn count(&self, method: &str) -> usize {
        self.methods().iter().filter(|name| *name == method).count()
    }
}

async fn serve(mut stream: TcpStream, script: Script, seen: Seen) -> io::Result<()> {
    let mut buffer = Vec::new();
    let mut tick = interval(Duration::from_millis(2));
    // The number of the next picture while it is playing.
    let mut playing: Option<u16> = None;
    let mut key_frame_asked = false;
    loop {
        tokio::select! {
            read = stream.read_buf(&mut buffer) => {
                if read? == 0 {
                    return Ok(());
                }
            }
            _ = tick.tick(), if playing.is_some() => {
                let number = playing.unwrap_or(0);
                let key = match script.sends {
                    Sends::KeyFrames => number.is_multiple_of(5),
                    Sends::OnRequest => std::mem::take(&mut key_frame_asked),
                    Sends::One => number == 0,
                    Sends::Nothing => false,
                };
                let quiet = script.sends == Sends::Nothing || script.sends == Sends::One && !key;
                if !quiet {
                    let unit: &[u8] = if key { &[0x65, 0x88, 1] } else { &[0x41, 0x9a, 2] };
                    let picture = rtp(number, u32::from(number) * 3_600, true, unit);
                    stream.write_all(&packet(0, &picture).unwrap()).await?;
                }
                playing = Some(number.wrapping_add(1));
            }
        }
        while let Some(text) = next(&mut buffer) {
            seen.lock().unwrap().push(text.clone());
            let method = text.split(' ').next().unwrap_or_default();
            if !text.contains("RTSP/1.0") {
                key_frame_asked |= method == "PLI";
                continue;
            }
            if method == "PAUSE" && script.pause == Pause::Closes {
                return Ok(());
            }
            let answer = answer(&script, method, &text);
            let done = answer.starts_with("RTSP/1.0 200");
            stream.write_all(answer.as_bytes()).await?;
            match method {
                "PLAY" if done => playing = Some(0),
                "PAUSE" | "TEARDOWN" if done => playing = None,
                _ => {}
            }
            if method == "PAUSE" && script.pause == Pause::ClosesLater {
                sleep(Duration::from_millis(50)).await;
                return Ok(());
            }
        }
    }
}

/// The next whole request, or the name of a packet.
fn next(buffer: &mut Vec<u8>) -> Option<String> {
    if let [b'$', _, high, low, ..] = buffer.as_slice() {
        let end = 4 + usize::from(u16::from_be_bytes([*high, *low]));
        let data = buffer.get(4..end)?;
        let name = if data.windows(2).any(|two| two == [0x81, 206]) {
            "PLI"
        } else {
            "RR"
        };
        buffer.drain(..end);
        return Some(name.to_owned());
    }
    let end = buffer.windows(4).position(|four| four == b"\r\n\r\n")? + 4;
    Some(buffer.drain(..end).map(char::from).collect())
}

fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
}

/// Digest without `qop` has no random part, so the right answer is always the same.
fn is_signed(challenge: &str, method: &str, text: &str) -> bool {
    let given = header(text, "Authorization");
    let expected = match offers([challenge]).digest.pop() {
        Some(digest) => {
            let uri = text.split(' ').nth(1).unwrap();
            DigestSession::new(digest)
                .unwrap()
                .sign(&login(), method, uri)
        }
        None => "Basic dm1zOmh1bnRlcjI=".to_owned(),
    };
    given == Some(expected.as_str())
}

fn answer(script: &Script, method: &str, text: &str) -> String {
    let cseq = header(text, "CSeq").unwrap();
    let with = |status: &str, more: &str| format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{more}");
    if let Some(challenge) = script.challenge
        && method != "OPTIONS"
        && !is_signed(challenge, method, text)
    {
        let more = format!("WWW-Authenticate: {challenge}\r\n\r\n");
        return with("401 Unauthorized", &more);
    }
    if let Some((_, status)) = script.refuses.filter(|(refused, _)| *refused == method) {
        return with(status, "\r\n");
    }
    match method {
        "OPTIONS" => with("200 OK", &format!("Public: {}\r\n\r\n", script.public)),
        "DESCRIBE" => {
            let sets = [h264_sps(640, 360), H264_PPS.to_vec()].map(|set| base64::encode(&set));
            let body = format!(
                "v=0\r\na=control:*\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
                 a=fmtp:96 sprop-parameter-sets={}\r\na=control:track=1\r\n",
                sets.join(",")
            );
            let length = body.len();
            let more = format!("Content-Length: {length}\r\n\r\n{body}");
            with("200 OK", &more)
        }
        "SETUP" => {
            let transport = "Transport: RTP/AVP/TCP;unicast;interleaved=0-1";
            let more = format!(
                "{transport}\r\nSession: 42;timeout={}\r\n\r\n",
                script.timeout
            );
            with("200 OK", &more)
        }
        _ if header(text, "Session") != Some("42") => with("454 Session Not Found", "\r\n"),
        "PAUSE" if script.pause == Pause::Refused => with("405 Method Not Allowed", "\r\n"),
        _ => with("200 OK", "\r\n"),
    }
}
