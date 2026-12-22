//! How a question is signed: the way the device offers, found out before a password is sent.

use bh_driver::{Challenge, DigestSession, Fault, Login, Offers, SignIn};
use bh_media::UtcMicros;
use ring::rand::{SystemRandom, generate};

use crate::token;

/// What is known about signing in to one device.
#[derive(Debug)]
pub(crate) struct Signing {
    /// `None` until the device asked for a login.
    pub way: SignIn,
    pub digest: Option<DigestSession>,
    /// The clock of the device minus ours, in microseconds.
    pub offset: i64,
    /// The device accepted the login once, so a later refusal is not about the password.
    pub proven: bool,
}

/// What goes along with one question. It is never shown: basic sign-in holds the password.
#[derive(Default)]
pub(crate) struct Signature {
    pub authorization: Option<String>,
    /// The header block of the ONVIF token.
    pub security: Option<String>,
}

impl Signing {
    pub fn new() -> Self {
        Self {
            way: SignIn::None,
            digest: None,
            offset: 0,
            proven: false,
        }
    }

    /// `now` is our clock.
    pub fn sign(
        &mut self,
        login: Option<&Login>,
        path: &str,
        now: UtcMicros,
    ) -> Result<Signature, Fault> {
        let mut signature = Signature::default();
        let Some(login) = login else {
            return Ok(signature);
        };
        match self.way {
            SignIn::None => {}
            SignIn::Digest => {
                signature.authorization = self
                    .digest
                    .as_mut()
                    .map(|session| session.sign(login, "POST", path));
            }
            SignIn::OnvifToken => {
                let created = now.get().saturating_add(self.offset);
                let created = UtcMicros::new(created).unwrap_or(now);
                signature.security = Some(token::security(login, &random()?, created));
            }
            SignIn::Basic => signature.authorization = Some(token::basic(login)),
        }
        Ok(signature)
    }
}

pub(crate) fn random() -> Result<[u8; 16], Fault> {
    // `ring` does not say why it failed.
    generate(&SystemRandom::new())
        .map(|random| random.expose())
        .map_err(|_| Fault::Internal {
            r#where: "random numbers for a question".to_owned(),
        })
}

/// What a device that refused an unsigned question wants.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    Digest(Challenge),
    Token,
    /// Basic is offered; whether the token is taken too, the device has to be asked.
    Basic,
    Unknown(Vec<String>),
}

/// The strongest. A refusal that offers nothing comes from a device that knows only the token.
pub(crate) fn strongest(offers: Offers) -> Offer {
    match offers.digest.into_iter().next() {
        Some(challenge) => Offer::Digest(challenge),
        None if offers.basic => Offer::Basic,
        None if offers.other.is_empty() => Offer::Token,
        None => Offer::Unknown(offers.other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bh_driver::offers;

    fn login() -> Login {
        Login {
            user: "vms".to_owned(),
            password: "secret-word".to_owned(),
        }
    }

    #[test]
    fn the_strongest_way_is_taken() {
        let best = |headers: &[&str]| strongest(offers(headers.iter().copied()));
        let digest = "Digest realm=\"a\", nonce=\"b\", qop=\"auth\"";
        assert!(matches!(
            best(&["Basic realm=\"a\"", digest]),
            Offer::Digest(_)
        ));
        assert_eq!(best(&["Basic realm=\"a\""]), Offer::Basic);
        assert_eq!(best(&[]), Offer::Token);
        assert_eq!(best(&["NTLM"]), Offer::Unknown(vec!["NTLM".to_owned()]));
    }

    #[test]
    fn the_token_follows_the_clock_of_the_device() {
        let mut signing = Signing::new();
        signing.way = SignIn::OnvifToken;
        signing.offset = -3_600_000_000;
        let now = crate::time::parse_time("2026-12-22T10:00:00Z").unwrap();
        let signed = signing.sign(Some(&login()), "/", now).unwrap();
        let security = signed.security.unwrap();
        assert!(security.contains(">2026-12-22T09:00:00Z<"));
        assert!(!security.contains("secret-word"));
    }

    #[test]
    fn without_a_way_nothing_is_sent() {
        let mut signing = Signing::new();
        let now = UtcMicros::new(0).unwrap();
        let signed = signing.sign(Some(&login()), "/", now).unwrap();
        assert!(signed.authorization.is_none() && signed.security.is_none());
        assert!(!format!("{signing:?}").contains("secret-word"));
    }
}
