//! Finds cameras by WS-Discovery: a question to a group of addresses, and whoever is an ONVIF
//! device answers. Nobody is signed in to.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

use crate::Scopes;
use crate::discovery::{TYPES, matches, probe};

const GROUP: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)), 3702);
/// Datagrams get lost, so each question is sent again after these times.
const REPEATS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(250),
    Duration::from_millis(1000),
];
/// Then the search ends: more is no network of cameras, or somebody who invents them.
const MAX_FOUND: usize = 500;
/// The largest datagram there is.
const MAX_ANSWER: usize = 64 * 1024;

/// A camera that answered. Every text in it is the camera's own and proves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundCamera {
    /// Where the answer came from: what it claims beside that may be of another network, or
    /// somebody else's.
    pub address: IpAddr,
    /// Of its service over HTTP; `None` for the usual one.
    pub port: Option<u16>,
    /// The addresses it names for its device service, over HTTP and HTTPS.
    pub services: Vec<String>,
    pub scopes: Scopes,
}

/// Hands over each camera once, as soon as it answers, until `limit` is over or 500 were found.
/// `own` is the address of this computer in the network to search; with `0.0.0.0` the system
/// chooses one of its networks. The error says why nothing could be sent.
pub async fn search(
    own: Ipv4Addr,
    limit: Duration,
    found: &(dyn Fn(FoundCamera) + Send + Sync),
) -> io::Result<()> {
    ask(GROUP, own, limit, found).await
}

async fn ask(
    group: SocketAddr,
    own: Ipv4Addr,
    limit: Duration,
    found: &(dyn Fn(FoundCamera) + Send + Sync),
) -> io::Result<()> {
    let began = Instant::now();
    let end = began + limit;
    // Bound to its address in that network, the system sends from there.
    let socket = UdpSocket::bind((own, 0)).await?;
    let mut questions = REPEATS.into_iter().map(|wait| began + wait).peekable();
    let mut known = HashSet::new();
    let mut bytes = vec![0_u8; MAX_ANSWER];
    while known.len() < MAX_FOUND {
        let now = Instant::now();
        if now >= end {
            break;
        }
        if questions.next_if(|due| *due <= now).is_some() {
            for kind in TYPES {
                let question = probe(kind, &id());
                let sending = socket.send_to(question.as_bytes(), group);
                if let Ok(sent) = timeout_at(end, sending).await {
                    sent?;
                }
            }
        }
        let until = questions.peek().map_or(end, |due| end.min(*due));
        let (count, from) = match timeout_at(until, socket.recv_from(&mut bytes)).await {
            Ok(Ok(received)) => received,
            // Windows reports here that an earlier datagram did not arrive.
            Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionReset => continue,
            Ok(Err(error)) => return Err(error),
            Err(_) => continue,
        };
        let address = from.ip();
        for one in matches(bytes.get(..count).unwrap_or_default()) {
            let port = one.port(&address.to_string());
            if known.len() < MAX_FOUND && known.insert((address, port)) {
                found(FoundCamera {
                    address,
                    port,
                    services: one.services,
                    scopes: one.scopes,
                });
            }
        }
    }
    Ok(())
}

/// A UUID. It only has to differ from others; it protects nothing.
fn id() -> String {
    let random = || RandomState::new().hash_one(0);
    let (one, two) = (random(), random());
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        one >> 32,
        (one >> 16) & 0xffff,
        one & 0xfff,
        two >> 52,
        two & 0xffff_ffff_ffff
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn answer(address: &str) -> String {
        format!(
            "<e><Body><ProbeMatches><ProbeMatch><Types>dn:NetworkVideoTransmitter</Types>\
             <Scopes>onvif://www.onvif.org/name/Gate</Scopes><XAddrs>{address}</XAddrs>\
             </ProbeMatch></ProbeMatches></Body></e>"
        )
    }

    /// What is found when every question gets all of `answers`.
    async fn found(answers: Vec<String>) -> Vec<FoundCamera> {
        let camera = UdpSocket::bind((HERE, 0)).await.unwrap();
        let group = camera.local_addr().unwrap();
        let answering = tokio::spawn(async move {
            let mut question = vec![0; MAX_ANSWER];
            while let Ok((_, from)) = camera.recv_from(&mut question).await {
                for answer in &answers {
                    let _ = camera.send_to(answer.as_bytes(), from).await;
                }
            }
        });
        let all = Mutex::new(Vec::new());
        let limit = Duration::from_millis(400);
        ask(group, HERE, limit, &|one| all.lock().unwrap().push(one))
            .await
            .unwrap();
        answering.abort();
        all.into_inner().unwrap()
    }

    #[tokio::test]
    async fn a_camera_that_answers_twice_is_found_once() {
        let service = "http://192.0.2.7:8080/onvif/device_service";
        let all = found(vec![
            "no XML".to_owned(),
            answer(service),
            answer(service),
            answer("http://192.0.2.7:8081/onvif/device_service"),
        ])
        .await;
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].address, IpAddr::V4(HERE));
        assert_eq!(all[0].port, Some(8080));
        assert_eq!(all[0].services, [service]);
        assert_eq!(all[0].scopes.name.as_deref(), Some("Gate"));
        assert_eq!(all[1].port, Some(8081));
    }

    #[tokio::test]
    async fn silence_ends_with_the_limit() {
        let began = Instant::now();
        assert_eq!(found(Vec::new()).await, []);
        assert!(began.elapsed() >= Duration::from_millis(400));
    }

    #[test]
    fn each_question_has_a_number_of_its_own() {
        assert_ne!(id(), id());
        assert_eq!(id().len(), 36);
    }
}
