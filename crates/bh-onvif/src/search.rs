//! Finds cameras by WS-Discovery: a question to a group of addresses, and whoever is an ONVIF
//! device answers. Nobody is signed in to.

use std::collections::HashSet;
use std::future::poll_fn;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::task::Poll;
use std::time::Duration;

use tokio::io::ReadBuf;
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
/// Of this computer, searched at the same time.
const MAX_NETWORKS: usize = 16;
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
/// `own` is the address of this computer in the network to search; `0.0.0.0` searches all of its
/// networks. The error says why nothing could be sent; one network of several that cannot be
/// searched only goes to the log.
pub async fn search(
    own: Ipv4Addr,
    limit: Duration,
    found: &(dyn Fn(FoundCamera) + Send + Sync),
) -> io::Result<()> {
    let own = if own.is_unspecified() {
        let all = if_addrs::get_if_addrs()?;
        let up = all.iter().filter(|one| one.is_oper_up());
        usable(up.map(|one| one.ip()))
    } else {
        vec![own]
    };
    ask(GROUP, &own, limit, found).await
}

/// The addresses a camera can be reached from, each once.
fn usable(all: impl Iterator<Item = IpAddr>) -> Vec<Ipv4Addr> {
    let mut own = Vec::new();
    for address in all {
        if let IpAddr::V4(address) = address
            && !(address.is_loopback() || address.is_link_local() || address.is_unspecified())
            && !own.contains(&address)
            && own.len() < MAX_NETWORKS
        {
            own.push(address);
        }
    }
    own
}

async fn ask(
    group: SocketAddr,
    own: &[Ipv4Addr],
    limit: Duration,
    found: &(dyn Fn(FoundCamera) + Send + Sync),
) -> io::Result<()> {
    let began = Instant::now();
    let end = began + limit;
    let mut failure = io::Error::other("this computer has no address in an IPv4 network");
    let mut sockets = Vec::new();
    for own in own {
        // Bound to its address in that network, the system sends from there.
        match UdpSocket::bind((*own, 0)).await {
            Ok(socket) => sockets.push(socket),
            Err(error) => failure = failed(error),
        }
    }
    let mut questions = REPEATS.into_iter().map(|wait| began + wait).peekable();
    let mut known = HashSet::new();
    let mut bytes = vec![0_u8; MAX_ANSWER];
    let mut turn = 0;
    while known.len() < MAX_FOUND {
        let now = Instant::now();
        if now >= end {
            break;
        }
        if questions.next_if(|due| *due <= now).is_some() {
            let mut able = Vec::new();
            for socket in sockets {
                match send(&socket, group, end).await {
                    Ok(()) => able.push(socket),
                    Err(error) => failure = failed(error),
                }
            }
            sockets = able;
        }
        if sockets.is_empty() {
            return Err(failure);
        }
        let until = questions.peek().map_or(end, |due| end.min(*due));
        turn = (turn + 1) % sockets.len();
        let Ok((at, heard)) = timeout_at(until, hear(&sockets, turn, &mut bytes)).await else {
            continue;
        };
        let (count, from) = match heard {
            Ok(received) => received,
            // Windows reports here that an earlier datagram did not arrive.
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => continue,
            Err(error) => {
                failure = failed(error);
                sockets.remove(at);
                continue;
            }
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

fn failed(error: io::Error) -> io::Error {
    bh_log::info!("a network cannot be searched for cameras: {error}");
    error
}

async fn send(socket: &UdpSocket, group: SocketAddr, end: Instant) -> io::Result<()> {
    for kind in TYPES {
        let question = probe(kind, &id());
        let sending = socket.send_to(question.as_bytes(), group);
        if let Ok(sent) = timeout_at(end, sending).await {
            sent?;
        }
    }
    Ok(())
}

/// The next datagram, and which socket it came to. The one at `turn` is looked at first, so that
/// a loud network does not hide the others.
async fn hear(
    sockets: &[UdpSocket],
    turn: usize,
    bytes: &mut [u8],
) -> (usize, io::Result<(usize, SocketAddr)>) {
    poll_fn(|context| {
        let all = sockets.iter().enumerate();
        for (at, socket) in all.clone().skip(turn).chain(all.take(turn)) {
            let mut buffer = ReadBuf::new(bytes);
            if let Poll::Ready(from) = socket.poll_recv_from(context, &mut buffer) {
                let count = buffer.filled().len();
                return Poll::Ready((at, from.map(|from| (count, from))));
            }
        }
        Poll::Pending
    })
    .await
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

    /// What is found from the addresses `own` when every question gets all of `answers`.
    async fn found(own: &[Ipv4Addr], answers: Vec<String>) -> Vec<FoundCamera> {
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
        ask(group, own, limit, &|one| all.lock().unwrap().push(one))
            .await
            .unwrap();
        answering.abort();
        all.into_inner().unwrap()
    }

    #[tokio::test]
    async fn a_camera_that_answers_twice_is_found_once() {
        let service = "http://192.0.2.7:8080/onvif/device_service";
        let answers = vec![
            "no XML".to_owned(),
            answer(service),
            answer(service),
            answer("http://192.0.2.7:8081/onvif/device_service"),
        ];
        // From two sockets, and an address that is not ours and is passed over.
        let own = [Ipv4Addr::new(192, 0, 2, 1), HERE, HERE];
        let all = found(&own, answers).await;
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
        assert_eq!(found(&[HERE], Vec::new()).await, []);
        assert!(began.elapsed() >= Duration::from_millis(400));
    }

    #[tokio::test]
    async fn a_computer_without_a_network_says_so() {
        let limit = Duration::from_millis(400);
        for own in [vec![], vec![Ipv4Addr::new(192, 0, 2, 1)]] {
            assert!(ask(GROUP, &own, limit, &|_| {}).await.is_err());
        }
    }

    #[test]
    fn only_addresses_that_reach_a_camera_are_used() {
        let all = [
            "127.0.0.1",
            "169.254.3.4",
            "192.0.2.1",
            "2001:db8::1",
            "198.51.100.1",
            "192.0.2.1",
        ];
        let own = usable(all.iter().map(|one| one.parse().unwrap()));
        assert_eq!(own, [[192, 0, 2, 1], [198, 51, 100, 1]].map(Ipv4Addr::from));
        let many = (0..100).map(|last| IpAddr::from([203, 0, 113, last]));
        assert_eq!(usable(many).len(), MAX_NETWORKS);
    }

    #[test]
    fn each_question_has_a_number_of_its_own() {
        assert_ne!(id(), id());
        assert_eq!(id().len(), 36);
    }
}
