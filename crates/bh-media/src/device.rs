//! How frames come from a device, and what else it may do. Drivers and the messages below them
//! both name these.

use std::fmt;

/// How the frames travel. The first two are encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// RTSP over TLS.
    Tls,
    /// RTSP through HTTPS.
    Https,
    Tcp,
    Udp,
    /// RTSP through HTTP, not encrypted.
    Http,
}

impl fmt::Display for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tls => "TLS",
            Self::Https => "HTTPS",
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
            Self::Http => "HTTP",
        })
    }
}

/// What a driver or a device may be able to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Function {
    Discovery,
    Settings,
    Profiles,
    Events,
    Ptz,
    Outputs,
    Talk,
    Clock,
    Recordings,
    Sound,
    Metadata,
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Discovery => "discovery",
            Self::Settings => "settings",
            Self::Profiles => "stream profiles",
            Self::Events => "events",
            Self::Ptz => "PTZ",
            Self::Outputs => "outputs",
            Self::Talk => "talk",
            Self::Clock => "clock",
            Self::Recordings => "recordings",
            Self::Sound => "sound",
            Self::Metadata => "metadata",
        })
    }
}
