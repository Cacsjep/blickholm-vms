//! One connection of the camera: it reads requests, plain or out of HTTP, and sends packets.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_rtp::base64;
use bh_rtp::testing::{h264_payloads, rtp};
use bh_rtsp_wire::message::packet;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval, sleep};

use super::{MAX_SEEN, Model, Pause, Script, Seen, Sends, Show, Udp, answer, header, is_signed};

/// A connection, plain or inside TLS.
pub(super) trait Both: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Both for T {}
pub(super) type Line = Box<dyn Both>;

/// Where the requests of a POST go: to the GET with the same cookie.
pub(super) type Tunnels = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Vec<u8>>>>>;

/// The two ports of a stream over UDP, and where its packets go.
struct Ports {
    rtp: UdpSocket,
    rtcp: UdpSocket,
    to: u16,
}

impl Ports {
    /// `None` when the request does not ask for UDP.
    async fn open(request: &str) -> io::Result<Option<Self>> {
        let asked = header(request, "Transport").and_then(|text| text.split_once("client_port="));
        let Some((_, ports)) = asked else {
            return Ok(None);
        };
        Ok(Some(Self {
            rtp: UdpSocket::bind(("127.0.0.1", 0)).await?,
            rtcp: UdpSocket::bind(("127.0.0.1", 0)).await?,
            to: ports.split('-').next().unwrap().parse().unwrap(),
        }))
    }

    fn own(&self) -> (u16, u16) {
        let port = |socket: &UdpSocket| socket.local_addr().unwrap().port();
        (port(&self.rtp), port(&self.rtcp))
    }
}

/// What a client sent to one of the ports.
async fn datagram(ports: &Option<Ports>) -> io::Result<&'static str> {
    let Some(ports) = ports else {
        return std::future::pending().await;
    };
    let (mut hole, mut report) = ([0; 2_000], [0; 2_000]);
    tokio::select! {
        came = ports.rtp.recv_from(&mut hole) => came.map(|_| "HOLE"),
        came = ports.rtcp.recv_from(&mut report) => {
            came.map(|(length, _)| name(&report[..length]))
        }
    }
}

fn name(data: &[u8]) -> &'static str {
    if data.windows(2).any(|two| two == [0x81, 206]) {
        "PLI"
    } else {
        "RR"
    }
}

/// What fits into a packet of every network.
const MAX_PAYLOAD: usize = 1_200;

/// The pictures of a camera that has its own. Numbers and times go on after a pause.
struct Film {
    show: Box<dyn Show>,
    every: Duration,
    sequence: u16,
    time: u32,
}

impl Film {
    /// The packets of the next picture, each with its number.
    fn next(&mut self, key_asked: bool) -> Vec<(u16, Vec<u8>)> {
        let step = u32::try_from(self.every.as_millis() * 90).unwrap();
        self.time = self.time.wrapping_add(step);
        let payloads = h264_payloads(&self.show.next(key_asked), MAX_PAYLOAD);
        let last = payloads.len() - 1;
        let numbered = payloads.iter().enumerate().map(|(at, payload)| {
            self.sequence = self.sequence.wrapping_add(1);
            let packet = rtp(self.sequence, self.time, at == last, payload);
            (self.sequence, packet)
        });
        numbered.collect()
    }
}

/// What one connection knows.
struct Serving {
    stream: Line,
    /// The requests, when they come by another connection.
    tunnel: Option<mpsc::UnboundedReceiver<Vec<u8>>>,
    script: Script,
    model: Arc<Model>,
    film: Option<Film>,
    seen: Seen,
    /// Of the track that was set up: 1 is video, 2 sound, 3 metadata.
    track: u8,
    ports: Option<Ports>,
    /// The number of the next packet while it is playing.
    playing: Option<u16>,
    key_frame_asked: bool,
    /// The packet that comes after the next one.
    held: Option<Vec<u8>>,
}

pub(super) async fn serve(
    mut stream: Line,
    model: Arc<Model>,
    seen: Seen,
    tunnels: Tunnels,
) -> io::Result<()> {
    let script = model.script;
    let mut buffer = Vec::new();
    while buffer.len() < 5 {
        if stream.read_buf(&mut buffer).await? == 0 {
            return Ok(());
        }
    }
    // A client that wants TLS, which this camera does not speak: it answers as real ones do.
    if buffer.starts_with(&[0x16, 3]) {
        return stream.write_all(b"RTSP/1.0 400 Bad Request\r\n\r\n").await;
    }
    let mut tunnel = None;
    if buffer.starts_with(b"GET /") || buffer.starts_with(b"POST ") {
        let request = loop {
            if let Some(request) = next(&mut buffer) {
                break request;
            }
            if stream.read_buf(&mut buffer).await? == 0 {
                return Ok(());
            }
        };
        let method = request.split(' ').next().unwrap();
        seen.lock().unwrap().push(request.clone());
        let cookie = header(&request, "x-sessioncookie").unwrap().to_owned();
        let signed = script
            .challenge
            .is_none_or(|challenge| is_signed(&model, challenge, method, &request));
        if method == "POST" {
            let to = tunnels.lock().unwrap().get(&cookie).cloned();
            if let Some(to) = to.filter(|_| signed) {
                return hand_on(stream, buffer, &to).await;
            }
            return Ok(());
        }
        let answer = match (script.refuses, script.challenge) {
            (Some(("GET", status)), _) => format!("HTTP/1.0 {status}\r\n\r\n"),
            (_, Some(challenge)) if !signed => {
                format!("HTTP/1.0 401 Unauthorized\r\nWWW-Authenticate: {challenge}\r\n\r\n")
            }
            _ => "HTTP/1.0 200 OK\r\nContent-Type: application/x-rtsp-tunnelled\r\n\r\n".to_owned(),
        };
        stream.write_all(answer.as_bytes()).await?;
        if !answer.contains(" 200 ") {
            return Ok(());
        }
        let (to, from) = mpsc::unbounded_channel();
        tunnels.lock().unwrap().insert(cookie, to);
        tunnel = Some(from);
    }
    let film = model.pictures.as_ref().map(|pictures| Film {
        show: pictures.begin(),
        every: pictures.every(),
        sequence: 0,
        time: 0,
    });
    let serving = Serving {
        stream,
        tunnel,
        script,
        model,
        film,
        seen,
        track: 1,
        ports: None,
        playing: None,
        key_frame_asked: false,
        held: None,
    };
    serving.run(buffer).await
}

/// The body of a POST: requests in base64, each with its own end.
async fn hand_on(
    mut stream: Line,
    mut text: Vec<u8>,
    to: &mpsc::UnboundedSender<Vec<u8>>,
) -> io::Result<()> {
    loop {
        let whole = text.len() / 4 * 4;
        for four in text.drain(..whole).collect::<Vec<u8>>().chunks(4) {
            let bytes = base64::decode(std::str::from_utf8(four).unwrap()).unwrap();
            if to.send(bytes).is_err() {
                return Ok(());
            }
        }
        if stream.read_buf(&mut text).await? == 0 {
            return Ok(());
        }
    }
}

impl Serving {
    async fn run(mut self, mut buffer: Vec<u8>) -> io::Result<()> {
        let mut tick = match &self.film {
            Some(film) => {
                let mut tick = interval(film.every);
                // The pictures of a pause are not made up for.
                tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                tick
            }
            None => interval(Duration::from_millis(2)),
        };
        loop {
            while let Some(text) = next(&mut buffer) {
                if !self.request(text).await? {
                    return Ok(());
                }
            }
            tokio::select! {
                read = more(&mut self.stream, &mut self.tunnel, &mut buffer) => {
                    if read? == 0 {
                        return Ok(());
                    }
                }
                // Windows tells here that an earlier packet did not arrive.
                came = datagram(&self.ports) => if let Ok(name) = came {
                    self.note(name.to_owned());
                },
                _ = tick.tick(), if self.playing.is_some() => self.tick().await?,
            }
        }
    }

    fn note(&mut self, text: String) {
        self.key_frame_asked |= text == "PLI";
        let mut seen = self.seen.lock().unwrap();
        if seen.len() < MAX_SEEN {
            seen.push(text);
        }
    }

    /// `false`: the connection is over.
    async fn request(&mut self, text: String) -> io::Result<bool> {
        self.note(text.clone());
        if !text.contains("RTSP/1.0") {
            return Ok(true);
        }
        let method = text.split(' ').next().unwrap_or_default();
        if method == "PAUSE" && self.script.pause == Pause::Closes {
            return Ok(false);
        }
        let ports = if method == "SETUP" {
            Ports::open(&text).await?
        } else {
            None
        };
        let own = ports.as_ref().map(Ports::own);
        let answer = answer(&self.model, method, &text, own);
        let done = answer.starts_with("RTSP/1.0 200");
        if method == "SETUP" && done {
            let url = text.split(' ').nth(1).unwrap_or_default();
            self.track = match url.chars().last() {
                Some('2') => 2,
                Some('3') => 3,
                _ => 1,
            };
            self.ports = ports;
        }
        self.write(answer.as_bytes()).await?;
        match method {
            "PLAY" if done => {
                self.playing = Some(0);
                // Without pictures of its own the first one is a key frame or not, as `Sends` says.
                self.key_frame_asked |= self.film.is_some();
            }
            "PAUSE" | "TEARDOWN" if done => {
                self.playing = None;
                self.held = None;
            }
            _ => {}
        }
        if method == "PAUSE" && self.script.pause == Pause::ClosesLater {
            sleep(Duration::from_millis(50)).await;
            return Ok(false);
        }
        Ok(true)
    }

    async fn tick(&mut self) -> io::Result<()> {
        let number = self.playing.unwrap_or(0);
        self.playing = Some(number.wrapping_add(1));
        if let Some(film) = &mut self.film {
            for (number, packet) in film.next(std::mem::take(&mut self.key_frame_asked)) {
                self.send(number, packet).await?;
            }
            return Ok(());
        }
        let key = match self.script.sends {
            Sends::KeyFrames => number.is_multiple_of(5),
            Sends::OnRequest => std::mem::take(&mut self.key_frame_asked),
            Sends::One => number == 0,
            Sends::Nothing => false,
        };
        if self.script.sends == Sends::Nothing || self.script.sends == Sends::One && !key {
            return Ok(());
        }
        let time = u32::from(number) * 3_600;
        let packet = match (self.track, key) {
            (2, _) => of_type(0, rtp(number, time, false, &[1, 2, 3])),
            // A document in two packets.
            (3, _) => {
                let last = !number.is_multiple_of(2);
                let text = if last {
                    "<tt:Event/></tt:MetadataStream>"
                } else {
                    "<tt:MetadataStream>"
                };
                let time = u32::from(number / 2) * 3_600;
                of_type(98, rtp(number, time, last, text.as_bytes()))
            }
            (_, true) => rtp(number, time, true, &[0x65, 0x88, 1]),
            (_, false) => rtp(number, time, true, &[0x41, 0x9a, 2]),
        };
        self.send(number, packet).await
    }

    async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes).await?;
        // Inside TLS some of it may wait for more.
        self.stream.flush().await
    }

    async fn send(&mut self, number: u16, data: Vec<u8>) -> io::Result<()> {
        let Some(ports) = &self.ports else {
            return self.write(&packet(0, &data).unwrap()).await;
        };
        // The very first one stays in front: nobody could know that one is missing before it.
        let row = match (self.script.udp, self.held.take()) {
            (Udp::Blocked, _) => return Ok(()),
            (Udp::Swaps, None) if number % 2 == 1 => {
                self.held = Some(data);
                return Ok(());
            }
            (_, Some(held)) => vec![data, held],
            (_, None) => vec![data],
        };
        for data in row {
            ports.rtp.send_to(&data, ("127.0.0.1", ports.to)).await?;
        }
        Ok(())
    }
}

fn of_type(payload_type: u8, mut packet: Vec<u8>) -> Vec<u8> {
    packet[1] = packet[1] & 0x80 | payload_type;
    packet
}

async fn more(
    stream: &mut Line,
    tunnel: &mut Option<mpsc::UnboundedReceiver<Vec<u8>>>,
    buffer: &mut Vec<u8>,
) -> io::Result<usize> {
    let Some(tunnel) = tunnel else {
        return stream.read_buf(buffer).await;
    };
    let bytes = tunnel.recv().await.unwrap_or_default();
    buffer.extend(&bytes);
    Ok(bytes.len())
}

/// The next whole request, or the name of a packet.
fn next(buffer: &mut Vec<u8>) -> Option<String> {
    if let [b'$', _, high, low, ..] = buffer.as_slice() {
        let end = 4 + usize::from(u16::from_be_bytes([*high, *low]));
        let name = name(buffer.get(4..end)?);
        buffer.drain(..end);
        return Some(name.to_owned());
    }
    let end = buffer.windows(4).position(|four| four == b"\r\n\r\n")? + 4;
    Some(buffer.drain(..end).map(char::from).collect())
}
