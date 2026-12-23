//! The whole driver against an invented camera: its ONVIF side answers by the name of what was
//! asked, its video comes from the camera of `bh-rtsp`'s tests. All names are made up.

mod connecting;
mod control;
mod events;
mod metadata;
mod profiles;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_driver::{
    At, Changed, DeviceEvent, DriverError, EventKind, EventSink, EventState, OutputChange, Report,
    SettingValue, SignIn, Sink, Take, Transport, Way,
};
use bh_media::{Codec, Frame};
use bh_rtsp::testing::camera::Script;
use bh_tls::Acceptor;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::*;

const LONG: Duration = Duration::from_secs(5);
const SPACES: &str = "xmlns:t=\"http://www.onvif.org/ver10/schema\" \
    xmlns:d=\"http://www.onvif.org/ver10/device/wsdl\" \
    xmlns:m=\"http://www.onvif.org/ver20/media/wsdl\" \
    xmlns:v=\"http://www.onvif.org/ver10/events/wsdl\" \
    xmlns:n=\"http://docs.oasis-open.org/wsn/b-2\" \
    xmlns:a=\"http://www.w3.org/2005/08/addressing\"";
const REFUSED: &str = "<s:Fault><s:Code><s:Value>s:Sender</s:Value><s:Subcode>\
    <s:Value xmlns:ter=\"http://www.onvif.org/ver10/error\">ter:ActionNotSupported</s:Value>\
    </s:Subcode></s:Code><s:Reason><s:Text xml:lang=\"en\">It says no</s:Text></s:Reason></s:Fault>";

/// In place of the prefix: the call is refused, like one the camera does not know.
const NO: &str = "";

/// What a call answers with: its name, its prefix and what is inside.
type Answers = Vec<(&'static str, &'static str, String)>;

struct Fake {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    /// Of two answers to the same call the first is given once, the last for ever.
    async fn new(answers: impl FnOnce(u16) -> Answers) -> Self {
        Self::over(None, answers).await
    }

    /// With an `acceptor` it speaks only TLS, without one only HTTP.
    async fn over(acceptor: Option<Acceptor>, answers: impl FnOnce(u16) -> Answers) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let mut answers = answers(port);
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, question) = next_question(&listener, acceptor.as_ref()).await;
                let called = |name: &str| question.contains(&format!("<q:{name}"));
                let is = |(name, _, _): &(&str, &str, String)| {
                    called(&format!("{name}>")) || called(&format!("{name}/"))
                };
                let place = answers.iter().position(is);
                let more = answers.iter().filter(|one| is(one)).count() > 1;
                let answer = place.map(|place| answers[place].clone());
                if more && let Some(place) = place {
                    answers.remove(place);
                }
                let (status, body) = match answer {
                    None | Some((_, NO, _)) => ("400 Bad Request", REFUSED.to_owned()),
                    Some((name, prefix, inside)) => {
                        let tag = format!("{prefix}:{name}Response");
                        ("200 OK", format!("<{tag}>{inside}</{tag}>"))
                    }
                };
                log.lock().unwrap().push(question);
                let body = format!(
                    "<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" {SPACES}>\
                     <s:Body>{body}</s:Body></s:Envelope>"
                );
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/soap+xml\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all((head + &body).as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        Self { port, asked, task }
    }

    fn count(&self, word: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|text| text.contains(word)).count()
    }
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Wire for T {}

/// Passes over connections without a question: those that only look whether there is TLS.
async fn next_question(
    listener: &TcpListener,
    acceptor: Option<&Acceptor>,
) -> (Box<dyn Wire>, String) {
    loop {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut stream: Box<dyn Wire> = match acceptor {
            None if is_tls(&tcp).await => continue,
            None => Box::new(tcp),
            Some(acceptor) => match acceptor.accept(tcp).await {
                Ok((stream, _)) => Box::new(stream),
                Err(_) => continue,
            },
        };
        let question = read_question(&mut stream).await;
        if !question.is_empty() {
            return (stream, question);
        }
    }
}

/// A handshake begins with this byte.
async fn is_tls(tcp: &TcpStream) -> bool {
    let mut first = [0];
    tcp.peek(&mut first).await.is_ok() && first == [0x16]
}

async fn read_question(stream: &mut Box<dyn Wire>) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut piece = [0_u8; 4096];
        let count = stream.read(&mut piece).await.unwrap_or(0);
        bytes.extend_from_slice(&piece[..count]);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            if count == 0 {
                return text;
            }
            continue;
        };
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|length| length.parse().ok())
            .unwrap_or(0);
        if body.len() >= length || count == 0 {
            return text;
        }
    }
}

fn profile(token: &str, name: &str, width: u32, height: u32) -> String {
    format!(
        "<m:Profiles token=\"{token}\"><m:Name>{name}</m:Name><m:Configurations>\
         <m:VideoSource token=\"c0\"><t:SourceToken>0</t:SourceToken></m:VideoSource>\
         <m:VideoEncoder token=\"e-{token}\" GovLength=\"25\">{}</m:VideoEncoder>\
         </m:Configurations></m:Profiles>",
        encoder(width, height, 25)
    )
}

fn encoder(width: u32, height: u32, rate: u32) -> String {
    format!(
        "<t:Name>e</t:Name><t:UseCount>1</t:UseCount><t:Encoding>H264</t:Encoding>\
         <t:Resolution><t:Width>{width}</t:Width><t:Height>{height}</t:Height></t:Resolution>\
         <t:RateControl><t:FrameRateLimit>{rate}</t:FrameRateLimit>\
         <t:BitrateLimit>4000</t:BitrateLimit></t:RateControl><t:Quality>5</t:Quality>"
    )
}

/// A camera with two profiles, one output, and its video at `rtsp`.
fn usual(port: u16, rtsp: u16) -> Answers {
    let service = |name: &str, path: &str| {
        format!(
            "<d:Service><d:Namespace>http://www.onvif.org/{name}/wsdl</d:Namespace>\
             <d:XAddr>http://127.0.0.1:{port}/{path}</d:XAddr></d:Service>"
        )
    };
    let services = service("ver10/device", "onvif/device_service")
        + &service("ver20/media", "media2")
        + &service("ver10/events", "events");
    vec![
        (
            "GetSystemDateAndTime",
            "d",
            "<d:SystemDateAndTime><t:DateTimeType>NTP</t:DateTimeType></d:SystemDateAndTime>"
                .to_owned(),
        ),
        (
            "GetDeviceInformation",
            "d",
            "<d:Manufacturer>Maker</d:Manufacturer><d:Model>M1</d:Model>\
             <d:FirmwareVersion>1.2</d:FirmwareVersion><d:SerialNumber>S1</d:SerialNumber>\
             <d:HardwareId>H</d:HardwareId>"
                .to_owned(),
        ),
        ("GetServices", "d", services),
        (
            "GetRelayOutputs",
            "d",
            "<d:RelayOutputs token=\"r1\"><t:Properties><t:Mode>Bistable</t:Mode>\
             </t:Properties></d:RelayOutputs>"
                .to_owned(),
        ),
        ("SetRelayOutputState", "d", String::new()),
        (
            "GetProfiles",
            "m",
            profile("p1", "Main", 1920, 1080) + &profile("p2", "Blickholm 1 small", 640, 360),
        ),
        (
            "GetStreamUri",
            "m",
            format!("<m:Uri>rtsp://198.51.100.1:{rtsp}/large?a=1</m:Uri>"),
        ),
        ("SetSynchronizationPoint", "m", String::new()),
    ]
}

struct Quiet;

impl Report for Quiet {
    fn step(&self, _: Step, _: StepState) {}
}

#[derive(Default)]
struct Collector {
    frames: Mutex<Vec<Arc<Frame>>>,
    events: Mutex<Vec<DeviceEvent>>,
}

impl Sink for Collector {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        self.frames.lock().unwrap().push(frame);
        Take::Taken
    }

    fn ended(&self, reason: DriverError) {
        panic!("{reason}");
    }
}

impl EventSink for Collector {
    fn event(&self, event: DeviceEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn at() -> At {
    At {
        server: "rec-1".to_owned(),
        driver: "onvif".to_owned(),
        address: "127.0.0.1".to_owned(),
        device: None,
        log: "the log".to_owned(),
    }
}

fn call(at: &At) -> Call<'_> {
    Call {
        at,
        limit: LONG,
        report: &Quiet,
    }
}

async fn connected(fake: &Fake, at: &At) -> Connected {
    let target = Target {
        port: Some(fake.port),
        login: None,
    };
    let known = Known::default();
    let connecting = OnvifDriver.connect(call(at), &target, &known);
    connecting.await.unwrap()
}

fn code<T>(result: Result<T, DriverError>) -> &'static str {
    result.map_or_else(|error| error.fault().code(), |_| "ok")
}
