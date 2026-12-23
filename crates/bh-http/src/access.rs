//! Who calls, who may call, and the one rule that compares the two.

use std::net::{IpAddr, SocketAddr};

use bh_model::fingerprint::Fingerprint;

/// Who may call a route. A caller on the wrong channel gets 404, as if the route were not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Anyone who reaches a channel: a browser, or a server that is not accepted yet.
    Open,
    /// Over the network only, and the client showed a certificate. Whether that certificate is
    /// welcome is the handler's decision.
    Peer,
    /// Over the network only, by a signed-in user of the page. A change that a page of another
    /// server asks for is refused.
    User,
    /// Over the local channel only.
    Local,
    /// Over the local channel only, and the caller is an administrator.
    LocalAdmin,
}

/// Who sent a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// Somebody on the network, with the certificate if one was shown.
    Network {
        /// Where the connection comes from.
        addr: SocketAddr,
        /// The certificate the client proved to own.
        fingerprint: Option<Fingerprint>,
    },
    /// A program on this computer.
    Local {
        /// Whether it runs with administrator rights.
        admin: bool,
    },
}

impl Caller {
    /// The fingerprint of the certificate the caller showed; always there in an
    /// [`Access::Peer`] route.
    pub fn fingerprint(&self) -> Option<&Fingerprint> {
        match self {
            Self::Network { fingerprint, .. } => fingerprint.as_ref(),
            Self::Local { .. } => None,
        }
    }

    /// Where the caller is; `None` is this computer.
    pub fn address(&self) -> Option<IpAddr> {
        match self {
            Self::Network { addr, .. } => Some(addr.ip().to_canonical()),
            Self::Local { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Allowed,
    /// The route does not exist on this channel.
    Hidden,
    NeedsCertificate,
    NeedsAdministrator,
}

pub(crate) fn verdict(access: Access, caller: &Caller) -> Verdict {
    match (access, caller) {
        // Whether somebody is signed in is asked later, because it needs the database.
        (Access::Open, _)
        | (Access::User, Caller::Network { .. })
        | (Access::Local, Caller::Local { .. }) => Verdict::Allowed,
        (Access::Peer, Caller::Network { fingerprint, .. }) => match fingerprint {
            Some(_) => Verdict::Allowed,
            None => Verdict::NeedsCertificate,
        },
        (Access::LocalAdmin, Caller::Local { admin }) => {
            if *admin {
                Verdict::Allowed
            } else {
                Verdict::NeedsAdministrator
            }
        }
        (Access::Peer | Access::User, Caller::Local { .. })
        | (Access::Local | Access::LocalAdmin, Caller::Network { .. }) => Verdict::Hidden,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_access_against_every_caller() {
        let addr = SocketAddr::from(([192, 0, 2, 1], 5000));
        let browser = Caller::Network {
            addr,
            fingerprint: None,
        };
        let peer = Caller::Network {
            addr,
            fingerprint: Some(Fingerprint::parse(&"ab".repeat(32)).unwrap()),
        };
        let user = Caller::Local { admin: false };
        let admin = Caller::Local { admin: true };

        use Verdict::{Allowed, Hidden, NeedsAdministrator, NeedsCertificate};
        let table = [
            (Access::Open, [Allowed, Allowed, Allowed, Allowed]),
            (Access::Peer, [NeedsCertificate, Allowed, Hidden, Hidden]),
            (Access::User, [Allowed, Allowed, Hidden, Hidden]),
            (Access::Local, [Hidden, Hidden, Allowed, Allowed]),
            (
                Access::LocalAdmin,
                [Hidden, Hidden, NeedsAdministrator, Allowed],
            ),
        ];
        for (access, expected) in table {
            let found = [&browser, &peer, &user, &admin].map(|caller| verdict(access, caller));
            assert_eq!(found, expected, "{access:?}");
        }
    }
}
