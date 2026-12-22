//! The two UDP ports of a stream: one for its packets, one for the reports about them (RTCP).

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bh_driver::Fault;
use tokio::net::UdpSocket;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::task::JoinHandle;
use tokio::time::sleep;

/// Several key frames of a large picture. They wait here while an answer is awaited.
const MAX_WAITING: usize = 4_096;
const MAX_PACKET: usize = 65_536;
/// How often a pair of ports is looked for.
const TRIES: usize = 32;

pub(crate) struct Udp {
    packets: Receiver<Vec<u8>>,
    reader: JoinHandle<()>,
    rtp: Arc<UdpSocket>,
    rtcp: Arc<UdpSocket>,
    camera: Ipv4Addr,
    /// The camera's ports, once it named them.
    to: Option<(u16, u16)>,
    pub ports: (u16, u16),
}

impl Drop for Udp {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Udp {
    /// Two free ports beside each other, the first of them even, at our address `own`. Only
    /// what comes from `camera` is taken.
    pub async fn open(own: Ipv4Addr, camera: Ipv4Addr) -> io::Result<Self> {
        let mut last = io::Error::from(io::ErrorKind::AddrInUse);
        for _ in 0..TRIES {
            match pair(own).await {
                Ok((rtp, rtcp, ports)) => {
                    let (rtp, rtcp) = (Arc::new(rtp), Arc::new(rtcp));
                    let (sender, packets) = mpsc::channel(MAX_WAITING);
                    let sockets = (Arc::clone(&rtp), Arc::clone(&rtcp));
                    let reader = tokio::spawn(read(sockets, camera, sender));
                    return Ok(Self {
                        packets,
                        reader,
                        rtp,
                        rtcp,
                        camera,
                        to: None,
                        ports,
                    });
                }
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    pub fn send_to(&mut self, ports: Option<(u16, u16)>) {
        self.to = ports;
    }

    /// The next packet. An empty one stands for a report of the camera (RTCP): it is not read, but
    /// shows that something arrives. Dropping the future loses nothing.
    pub async fn receive(&mut self) -> Vec<u8> {
        match self.packets.recv().await {
            Some(packet) => packet,
            // The reader never ends by itself.
            None => std::future::pending().await,
        }
    }

    /// Before a start: forgets what came of the time before, and sends one packet from each port
    /// to the camera, so that a firewall or router on the way lets the answers through.
    pub async fn begin(&mut self, report: &[u8]) {
        while self.packets.try_recv().is_ok() {}
        if let Some((port, _)) = self.to {
            // An RTP packet without content.
            let empty = [0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            send(&self.rtp, &empty, self.camera, port).await;
        }
        self.report(report).await;
    }

    pub async fn report(&self, bytes: &[u8]) {
        if let Some((_, port)) = self.to {
            send(&self.rtcp, bytes, self.camera, port).await;
        }
    }

    pub fn blocked(&self) -> Fault {
        Fault::StreamUdpBlocked {
            ports: vec![self.ports.0, self.ports.1],
        }
    }
}

/// A packet that is not sent is like one lost on the way.
async fn send(socket: &UdpSocket, bytes: &[u8], to: Ipv4Addr, port: u16) {
    if let Err(error) = socket.send_to(bytes, (to, port)).await {
        bh_log::debug!("a UDP packet was not sent: {error}");
    }
}

async fn pair(own: Ipv4Addr) -> io::Result<(UdpSocket, UdpSocket, (u16, u16))> {
    let one = UdpSocket::bind((own, 0)).await?;
    let port = one.local_addr()?.port();
    // The other one is above an even and below an odd port. None of them is 0.
    let beside = UdpSocket::bind((own, port ^ 1)).await?;
    if port % 2 == 0 {
        Ok((one, beside, (port, port ^ 1)))
    } else {
        Ok((beside, one, (port ^ 1, port)))
    }
}

/// Empties the socket as fast as it can: what it cannot hold is lost.
async fn read(
    (rtp, rtcp): (Arc<UdpSocket>, Arc<UdpSocket>),
    camera: Ipv4Addr,
    to: Sender<Vec<u8>>,
) {
    let mut buffer = vec![0; MAX_PACKET];
    let mut report = vec![0; MAX_PACKET];
    loop {
        let (came, is_report) = tokio::select! {
            came = rtp.recv_from(&mut buffer) => (came, false),
            came = rtcp.recv_from(&mut report) => (came, true),
        };
        match came {
            Ok((length, SocketAddr::V4(from))) if *from.ip() == camera => {
                let packet = buffer.get(..length).filter(|_| !is_report);
                // Without room the packet is lost, and counted as that.
                let _ = to.try_send(packet.unwrap_or_default().to_vec());
            }
            Ok(_) => {}
            // Windows tells here that an earlier packet of ours did not arrive.
            Err(_) => sleep(Duration::from_millis(5)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[tokio::test]
    async fn packets_of_the_camera_come_in_and_those_of_others_do_not() {
        let mut udp = Udp::open(HERE, HERE).await.unwrap();
        assert_eq!((udp.ports.0 % 2, udp.ports.0 + 1), (0, udp.ports.1));
        let camera = UdpSocket::bind((HERE, 0)).await.unwrap();
        camera.send_to(b"abc", (HERE, udp.ports.0)).await.unwrap();
        assert_eq!(udp.receive().await, b"abc");
        // A report only shows that something arrives.
        camera.send_to(b"abc", (HERE, udp.ports.1)).await.unwrap();
        assert!(udp.receive().await.is_empty());

        let mut other = Udp::open(HERE, Ipv4Addr::new(192, 0, 2, 1)).await.unwrap();
        camera.send_to(b"abc", (HERE, other.ports.0)).await.unwrap();
        let nothing = tokio::time::timeout(Duration::from_millis(50), other.receive()).await;
        assert!(nothing.is_err());
    }

    #[tokio::test]
    async fn the_way_back_is_opened_from_both_ports() {
        let mut udp = Udp::open(HERE, HERE).await.unwrap();
        let mut camera = Vec::new();
        for _ in 0..2 {
            camera.push(UdpSocket::bind((HERE, 0)).await.unwrap());
        }
        let port = |at: usize| camera[at].local_addr().unwrap().port();
        udp.send_to(Some((port(0), port(1))));
        udp.begin(b"report").await;
        let mut buffer = [0; 100];
        for (socket, length, from) in [(&camera[0], 12, udp.ports.0), (&camera[1], 6, udp.ports.1)]
        {
            let (got, address) = socket.recv_from(&mut buffer).await.unwrap();
            assert_eq!((got, address.port()), (length, from));
        }
    }
}
