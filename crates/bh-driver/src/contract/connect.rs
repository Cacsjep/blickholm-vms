//! Finding out whether a device is ours, and signing in to it.

use std::fmt;
use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;

use super::Device;
use crate::fault::Warning;

/// User and password. They are shown nowhere, not even by `{:?}`.
#[derive(Clone)]
pub struct Login {
    pub user: String,
    pub password: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Login(***)")
    }
}

/// How to reach the device at the address of the call.
#[derive(Debug, Clone, Default)]
pub struct Target {
    /// `None`: the usual ports of the driver.
    pub port: Option<u16>,
    pub login: Option<Login>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    No { why: String },
    Yes { certainty: Certainty, why: String },
}

/// A larger one is more certain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Certainty {
    Possible,
    Likely,
    /// The maker's own interface answered.
    Exact,
}

/// What is remembered from the last time. Empty for a new device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// It counts whenever an encrypted way is asked: another certificate is `Fault::TlsChanged`,
    /// none at all `Fault::TlsLost`, and no open way is taken instead. Where a person set an open
    /// transport for a stream, that is done and the certificate is not looked at.
    pub certificate: Option<Fingerprint>,
    /// A weaker way to sign in than this is `Fault::AuthWeaker`. A driver that chooses between
    /// encrypted and open by itself, as ONVIF does with HTTPS, never leaves an encrypted one for
    /// an open one: `Fault::TlsLost`.
    pub way: Option<Way>,
}

/// The ways to sign in. A larger one is stronger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SignIn {
    None,
    Basic,
    OnvifToken,
    Digest,
}

impl fmt::Display for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "no login",
            Self::Basic => "basic",
            Self::OnvifToken => "ONVIF token",
            Self::Digest => "digest",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    /// The connection for questions and settings. A stream says its own way: `Running::transport`.
    pub encrypted: bool,
    pub sign_in: SignIn,
}

impl Way {
    /// Weaker in either part. Then somebody may stand in between, and a person decides.
    pub fn is_weaker_than(self, before: Self) -> bool {
        self.sign_in < before.sign_in || (before.encrypted && !self.encrypted)
    }
}

pub struct Connected {
    pub device: Arc<dyn Device>,
    pub way: Way,
    /// The one the device showed, to be remembered. `None` without encryption.
    pub certificate: Option<Fingerprint>,
    pub warnings: Vec<Warning>,
}
