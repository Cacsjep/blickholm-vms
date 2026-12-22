//! Digest sign-in for HTTP and RTSP (RFC 7616 and the older RFC 2617): the password never
//! travels, only a hash over it and a number of the device.

mod challenge;
mod md5;

use std::fmt;

use ring::rand::{SystemRandom, generate};

pub use challenge::{Challenge, Offers, offers};

use crate::contract::connect::Login;
use crate::fault::Fault;

/// A larger one is stronger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Algorithm {
    Md5,
    Sha256,
}

impl Algorithm {
    fn hash(self, text: &str) -> String {
        match self {
            Self::Md5 => to_hex(&md5::md5(text.as_bytes())),
            Self::Sha256 => {
                to_hex(ring::digest::digest(&ring::digest::SHA256, text.as_bytes()).as_ref())
            }
        }
    }
}

impl fmt::Display for Algorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Md5 => "MD5",
            Self::Sha256 => "SHA-256",
        })
    }
}

/// Signs the questions of one connection until the device sends a new challenge.
#[derive(Debug, Clone)]
pub struct DigestSession {
    challenge: Challenge,
    cnonce: String,
    count: u32,
}

impl DigestSession {
    pub fn new(challenge: Challenge) -> Result<Self, Fault> {
        // `ring` does not say why it failed.
        let random: [u8; 16] = generate(&SystemRandom::new())
            .map_err(|_| Fault::Internal {
                r#where: "random numbers for the sign-in".to_owned(),
            })?
            .expose();
        Ok(Self::with_cnonce(challenge, to_hex(&random)))
    }

    fn with_cnonce(challenge: Challenge, cnonce: String) -> Self {
        Self {
            challenge,
            cnonce,
            count: 0,
        }
    }

    /// The value of the `Authorization` header for one question. `uri` is exactly what stands
    /// in the request line: the path for HTTP, the whole address for RTSP.
    pub fn sign(&mut self, login: &Login, method: &str, uri: &str) -> String {
        self.count = self.count.wrapping_add(1);
        let Challenge {
            realm,
            nonce,
            opaque,
            algorithm,
            named,
            session,
            qop,
            ..
        } = &self.challenge;
        let (cnonce, count) = (&self.cnonce, format!("{:08x}", self.count));

        let mut who = algorithm.hash(&format!("{}:{realm}:{}", login.user, login.password));
        if *session {
            who = algorithm.hash(&format!("{who}:{nonce}:{cnonce}"));
        }
        let what = algorithm.hash(&format!("{method}:{uri}"));
        let response = algorithm.hash(&if *qop {
            format!("{who}:{nonce}:{count}:{cnonce}:auth:{what}")
        } else {
            format!("{who}:{nonce}:{what}")
        });

        let mut header = format!(
            "Digest username={}, realm={}, nonce={}, uri={}, response=\"{response}\"",
            quoted(&login.user),
            quoted(realm),
            quoted(nonce),
            quoted(uri),
        );
        // An old device gets only what it asked for.
        if *named {
            let session = if *session { "-sess" } else { "" };
            header.push_str(&format!(", algorithm={algorithm}{session}"));
        }
        if let Some(opaque) = opaque {
            header.push_str(&format!(", opaque={}", quoted(opaque)));
        }
        if *qop {
            header.push_str(&format!(", qop=auth, nc={count}"));
        }
        if *qop || *session {
            header.push_str(&format!(", cnonce={}", quoted(cnonce)));
        }
        header
    }
}

/// A control character would end the header early and is left out. No device knows a user with
/// one, so it answers that the login is wrong.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars().filter(|c| !c.is_control()) {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_2617: &str = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
         nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", \
         opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";

    fn login(password: &str) -> Login {
        Login {
            user: "Mufasa".to_owned(),
            password: password.to_owned(),
        }
    }

    fn session(header: &str, cnonce: &str) -> DigestSession {
        let challenge = offers([header]).digest.remove(0);
        DigestSession::with_cnonce(challenge, cnonce.to_owned())
    }

    fn signed(session: &mut DigestSession, password: &str) -> String {
        session.sign(&login(password), "GET", "/dir/index.html")
    }

    #[test]
    fn the_example_of_rfc_2617() {
        let mut session = session(RFC_2617, "0a4f113b");
        assert_eq!(
            signed(&mut session, "Circle Of Life"),
            "Digest username=\"Mufasa\", realm=\"testrealm@host.com\", \
             nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", uri=\"/dir/index.html\", \
             response=\"6629fae49393a05397450978507c4ef1\", \
             opaque=\"5ccc069c403ebaf9f0171e9517f40e41\", qop=auth, nc=00000001, \
             cnonce=\"0a4f113b\""
        );
        let second = signed(&mut session, "Circle Of Life");
        assert!(second.contains("nc=00000002"), "{second}");
        assert!(second.contains("15b6bb427e3fecd23a43cb702ce447d5"));
    }

    #[test]
    fn the_examples_of_rfc_7616() {
        for (algorithm, response) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            (
                "SHA-256",
                "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1",
            ),
        ] {
            let header = format!(
                "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", \
                 algorithm={algorithm}, nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
                 opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
            );
            let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
            let answer = signed(&mut session(&header, cnonce), "Circle of Life");
            assert!(answer.contains(&format!("response=\"{response}\"")));
            assert!(answer.contains(&format!("algorithm={algorithm},")));
        }
    }

    // The two below are not in the RFCs; their values were computed with another MD5.

    #[test]
    fn a_device_without_qop_gets_the_oldest_form() {
        let header = RFC_2617.replace("qop=\"auth,auth-int\", ", "");
        let answer = signed(&mut session(&header, "0a4f113b"), "Circle Of Life");
        assert!(answer.contains("response=\"670fd8c2df070c60b045671b8b24ff02\""));
        for left_out in ["qop", "nc=", "cnonce", "algorithm"] {
            assert!(!answer.contains(left_out), "{answer}");
        }
    }

    #[test]
    fn a_session_hash_holds_both_nonces() {
        let header = format!("{RFC_2617}, algorithm=MD5-sess");
        let answer = signed(&mut session(&header, "0a4f113b"), "Circle Of Life");
        assert!(answer.contains("response=\"8e3825c57e897f5a0dec6c2d4e5059d0\""));
        assert!(answer.contains("algorithm=MD5-sess"));
    }

    #[test]
    fn nothing_breaks_out_of_the_header() {
        assert_eq!(quoted("a\"b\\c\r\nX: y"), r#""a\"b\\cX: y""#);
    }

    #[test]
    fn the_password_is_not_in_the_answer_and_cnonces_differ() {
        let challenge = offers([RFC_2617]).digest.remove(0);
        let mut one = DigestSession::new(challenge.clone()).unwrap();
        let other = DigestSession::new(challenge).unwrap();
        assert_ne!(one.cnonce, other.cnonce);
        assert!(!signed(&mut one, "secret-word").contains("secret-word"));
        assert!(!format!("{:?}", login("secret-word")).contains("secret-word"));
    }
}
