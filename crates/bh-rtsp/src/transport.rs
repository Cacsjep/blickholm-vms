//! How the frames of a stream come from the camera. It is a setting of the stream.

use bh_driver::Fault;

/// Where cameras listen for encrypted RTSP, unless somebody changed it.
pub const SECURE_PORT: u16 = 322;
/// Of the camera's encrypted web page, unless somebody changed it.
pub const HTTPS_PORT: u16 = 443;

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
    /// RTSP and its packets inside one TLS connection, mostly to [`SECURE_PORT`]. Only for
    /// [`crate::connect_secure`].
    Secure { port: u16 },
    /// Like `Http`, with both connections inside TLS, to the port of the encrypted web page,
    /// mostly [`HTTPS_PORT`]. Many cameras send encrypted video only so. Only for
    /// [`crate::connect_secure`].
    Https { port: u16 },
}

/// The encrypted ways to a camera, in the order for [`crate::connect_encrypted`]. `https` is the
/// port at which the device is known to answer HTTPS.
pub fn encrypted_ways(https: Option<u16>) -> [Transport; 2] {
    let secure = Transport::Secure { port: SECURE_PORT };
    match https {
        Some(port) => [Transport::Https { port }, secure],
        None => [secure, Transport::Https { port: HTTPS_PORT }],
    }
}

impl Transport {
    /// By the names of `bh-driver`.
    pub fn named(self) -> bh_driver::Transport {
        match self {
            Self::Udp => bh_driver::Transport::Udp,
            Self::Tcp => bh_driver::Transport::Tcp,
            Self::Http { .. } => bh_driver::Transport::Http,
            Self::Secure { .. } => bh_driver::Transport::Tls,
            Self::Https { .. } => bh_driver::Transport::Https,
        }
    }

    pub(crate) fn is_encrypted(self) -> bool {
        matches!(self, Self::Secure { .. } | Self::Https { .. })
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
