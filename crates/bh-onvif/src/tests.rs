//! An invented camera: it answers a dialogue written by hand, one connection for each question,
//! and hands back what it was asked. All addresses and names are made up.

mod answers;
mod events;
mod faults;
mod http;
mod https;
mod sign_in;

use std::time::Duration;

use bh_driver::Login;
use bh_tls::Acceptor;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::camera::{Camera, Target};
use crate::read::{Opened, Reader, open};
use crate::soap::{DEVICE, EVENTS, MEDIA1, MEDIA2, SOAP_12, TT, WSNT};

const PASSWORD: &str = "secret-word";
const DIGEST: &str = "WWW-Authenticate: Digest realm=\"cam\", nonce=\"one\", qop=\"auth\"\r\n";

struct Fake {
    port: u16,
    task: JoinHandle<Vec<String>>,
}

/// Each step is a word the question must hold, and the raw answer to it.
async fn fake(steps: Vec<(&'static str, String)>) -> Fake {
    fake_over(None, steps).await
}

/// With an `acceptor` it speaks only TLS, without one only HTTP.
async fn fake_over(acceptor: Option<Acceptor>, steps: Vec<(&'static str, String)>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let mut asked = Vec::new();
        for (word, answer) in steps {
            let (mut stream, question) = next_question(&listener, acceptor.as_ref()).await;
            assert!(question.contains(word), "wanted {word}, got {question}");
            asked.push(question);
            stream.write_all(answer.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
        }
        asked
    });
    Fake { port, task }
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

/// Empty when the connection ends without a question.
async fn read_question(stream: &mut Box<dyn Wire>) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut piece = [0_u8; 4096];
        let count = stream.read(&mut piece).await.unwrap_or(0);
        if count == 0 && bytes.is_empty() {
            return String::new();
        }
        bytes.extend_from_slice(&piece[..count]);
        let text = String::from_utf8(bytes.clone()).unwrap();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap();
            if body.len() >= length.parse().unwrap() {
                return text;
            }
        }
        assert!(count > 0, "the question was cut off");
    }
}

impl Fake {
    fn target(&self) -> Target {
        Target {
            host: "127.0.0.1".to_owned(),
            port: Some(self.port),
            login: Some(Login {
                user: "vms".to_owned(),
                password: PASSWORD.to_owned(),
            }),
            certificate: None,
            encrypted: false,
            before: None,
        }
    }

    async fn connect(&self) -> Camera {
        Camera::connect(&self.target()).await.unwrap()
    }

    /// All questions; every step must have been asked.
    async fn asked(self) -> Vec<String> {
        let asked = timeout(Duration::from_secs(5), self.task);
        asked.await.expect("a step was never asked").unwrap()
    }
}

fn http(status: &str, headers: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\n\r\n{body}")
}

fn envelope(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><E:Envelope xmlns:E=\"{SOAP_12}\" xmlns:d=\"{DEVICE}\" \
         xmlns:m=\"{MEDIA2}\" xmlns:o=\"{MEDIA1}\" xmlns:e=\"{EVENTS}\" xmlns:n=\"{WSNT}\" \
         xmlns:t=\"{TT}\"><E:Body>{body}</E:Body></E:Envelope>"
    )
}

fn soap(body: &str) -> String {
    http("200 OK", "", &envelope(body))
}

fn fault_body(subcode: &str, reason: &str) -> String {
    envelope(&format!(
        "<E:Fault xmlns:ter=\"http://www.onvif.org/ver10/error\"><E:Code><E:Value>E:Sender\
         </E:Value><E:Subcode><E:Value>ter:Odd</E:Value><E:Subcode><E:Value>{subcode}</E:Value>\
         </E:Subcode></E:Subcode></E:Code><E:Reason><E:Text xml:lang=\"en\">{reason}</E:Text>\
         </E:Reason></E:Fault>"
    ))
}

fn fault(status: &str, subcode: &str) -> String {
    http(status, "", &fault_body(subcode, "It says no"))
}

fn clock(time: &str) -> String {
    let [hour, minute, second] = [0, 3, 6].map(|at| time[at..at + 2].to_owned());
    soap(&format!(
        "<d:GetSystemDateAndTimeResponse><d:SystemDateAndTime><t:UTCDateTime><t:Time>\
         <t:Hour>{hour}</t:Hour><t:Minute>{minute}</t:Minute><t:Second>{second}</t:Second>\
         </t:Time><t:Date><t:Year>2020</t:Year><t:Month>2</t:Month><t:Day>29</t:Day></t:Date>\
         </t:UTCDateTime></d:SystemDateAndTime></d:GetSystemDateAndTimeResponse>"
    ))
}

fn information() -> String {
    soap(
        "<d:GetDeviceInformationResponse><d:Manufacturer>Example</d:Manufacturer>\
         <d:Model>C1</d:Model><d:FirmwareVersion>1.2</d:FirmwareVersion>\
         </d:GetDeviceInformationResponse>",
    )
}

/// With Media2, events, and a foreign host in every address.
fn services() -> String {
    let service = |namespace: &str, path: &str, more: &str| {
        format!(
            "<d:Service><d:Namespace>{namespace}</d:Namespace>\
             <d:XAddr>http://198.51.100.9/{path}</d:XAddr>{more}</d:Service>"
        )
    };
    soap(&format!(
        "<d:GetServicesResponse>{}{}{}</d:GetServicesResponse>",
        service(DEVICE, "onvif/device_service", ""),
        service(MEDIA2, "media2", ""),
        service(
            EVENTS,
            "events",
            "<d:Capabilities><e:Capabilities MaxPullPoints=\"4\"/></d:Capabilities>"
        ),
    ))
}

/// The beginning with a camera that wants no login.
fn open_camera() -> Vec<(&'static str, String)> {
    vec![
        ("GetSystemDateAndTime", clock("10:11:12")),
        ("GetDeviceInformation", information()),
        ("GetServices", services()),
    ]
}

fn parsed<T>(namespace: &str, name: &str, body: &str, read: Reader<T>) -> T {
    match open(envelope(body).as_bytes(), namespace, name, read) {
        Ok(Opened::Answer(answer)) => answer,
        Ok(Opened::Fault(fault)) => panic!("{fault:?}"),
        Err(problem) => panic!("{problem}"),
    }
}
