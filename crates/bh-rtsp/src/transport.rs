//! How the frames of a stream come from the camera. It is a setting of the stream.

use bh_driver::Fault;

/// What a stream is set to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Transport {
    /// Packets of their own. When none arrive, or the camera refuses, the session changes to
    /// TCP by itself and says why.
    #[default]
    Udp,
    /// Inside the RTSP connection.
    Tcp,
    /// RTSP and its packets inside two HTTP connections, for a way that lets nothing else
    /// through. The port is that of the camera's web page, mostly 80.
    Http { port: u16 },
    /// RTSP over TLS. **Not built yet**: [`crate::connect`] refuses it.
    Secure,
}

impl Transport {
    /// By the names of `bh-driver`.
    pub fn named(self) -> bh_driver::Transport {
        match self {
            Self::Udp => bh_driver::Transport::Udp,
            Self::Tcp => bh_driver::Transport::Tcp,
            Self::Http { .. } => bh_driver::Transport::Http,
            Self::Secure => bh_driver::Transport::Tls,
        }
    }

    /// The gap: it is ours and not the camera's, and the error says so.
    pub(crate) fn not_built() -> Fault {
        Fault::Internal {
            r#where: "encrypted RTSP is not built yet".to_owned(),
        }
    }
}

/// The transport in use, and why it is not the one that was set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InUse {
    pub transport: Transport,
    /// `StreamUdpBlocked`: nothing arrived. `StreamTransportRefused`: the camera does not send
    /// over UDP. `Internal`: this computer had no ports for it.
    pub changed: Option<Fault>,
}
