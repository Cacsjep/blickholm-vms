//! Signing in: digest before basic, and a wrong password is sent only once.

use bh_driver::{DigestSession, Fault, Login, SignIn, offers};
use bh_rtp::base64;

const LEFT_OUT: &str = "(left out, because it holds the login)";

enum Way {
    None,
    Basic,
    Digest(DigestSession),
}

/// Signs the requests to one camera, over a new connection too.
pub(crate) struct Signer {
    login: Option<Login>,
    before: Option<SignIn>,
    way: Way,
    /// The camera took a signed request, so the password is right.
    proven: bool,
}

impl Signer {
    pub fn new(login: Option<Login>, before: Option<SignIn>) -> Self {
        Self {
            login,
            before,
            way: Way::None,
            proven: false,
        }
    }

    /// The way in use. `None` as long as the camera asked for no login.
    pub fn used(&self) -> SignIn {
        match self.way {
            Way::None => SignIn::None,
            Way::Basic => SignIn::Basic,
            Way::Digest(_) => SignIn::Digest,
        }
    }

    pub fn user(&self) -> Option<&str> {
        self.login.as_ref().map(|login| login.user.as_str())
    }

    /// The value of the `Authorization` header, once the camera asked for one.
    pub fn header(&mut self, method: &str, uri: &str) -> Option<String> {
        let login = self.login.as_ref()?;
        match &mut self.way {
            Way::None => None,
            Way::Basic => Some(basic(login)),
            Way::Digest(session) => Some(session.sign(login, method, uri)),
        }
    }

    pub fn taken(&mut self) {
        self.proven = true;
    }

    /// The camera answered 401 with these `WWW-Authenticate` headers. `signed` counts how often
    /// this request already went out signed. After `Ok` it is to be sent again.
    pub fn challenged<'a>(
        &mut self,
        headers: impl Iterator<Item = &'a str>,
        signed: u32,
    ) -> Result<(), Fault> {
        let Some(login) = &self.login else {
            return Err(Fault::AuthMissing);
        };
        let offers = offers(headers);
        let digest = offers.digest.into_iter().next();
        if signed > 0 {
            // Only the number of the camera is used up, not the password wrong. Some cameras do
            // not say so, but then a request was already taken.
            let used_up = signed == 1
                && digest
                    .as_ref()
                    .is_some_and(|challenge| challenge.is_stale() || self.proven);
            if !used_up {
                return Err(Fault::AuthWrongPassword {
                    user: login.user.clone(),
                });
            }
        }
        self.way = match digest {
            Some(challenge) => Way::Digest(DigestSession::new(challenge)?),
            None if offers.basic => match self.before {
                Some(before) if before > SignIn::Basic => {
                    return Err(Fault::AuthWeaker {
                        before,
                        now: SignIn::Basic,
                    });
                }
                _ => Way::Basic,
            },
            None => {
                return Err(Fault::AuthMethod {
                    offered: offers.other,
                });
            }
        };
        Ok(())
    }

    /// Text of the camera, for an error. One that repeats our login is left out.
    pub fn hide(&self, text: &str) -> String {
        let repeats = self.login.as_ref().is_some_and(|login| {
            let holds = |secret: &str| !secret.is_empty() && text.contains(secret);
            let coded = basic(login);
            holds(&login.password) || holds(coded.trim_start_matches("Basic "))
        });
        let shown = if repeats { LEFT_OUT } else { text };
        shown.to_owned()
    }
}

fn basic(login: &Login) -> String {
    let both = format!("{}:{}", login.user, login.password);
    format!("Basic {}", base64::encode(both.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "Digest realm=\"r\", nonce=\"1\"";
    const STALE: &str = "Digest realm=\"r\", nonce=\"2\", stale=true";
    const BASIC: &str = "Basic realm=\"r\"";

    fn signer(before: Option<SignIn>) -> Signer {
        let login = Login {
            user: "vms".to_owned(),
            password: "hunter2".to_owned(),
        };
        Signer::new(Some(login), before)
    }

    fn code(result: Result<(), Fault>) -> &'static str {
        result.map_or_else(|fault| fault.code(), |()| "ok")
    }

    #[test]
    fn digest_comes_first() {
        let mut signer = signer(None);
        assert_eq!(signer.header("OPTIONS", "rtsp://a/"), None);
        signer.challenged([BASIC, DIGEST].into_iter(), 0).unwrap();
        assert_eq!(signer.used(), SignIn::Digest);
        let header = signer.header("OPTIONS", "rtsp://a/").unwrap();
        assert!(header.starts_with("Digest username=\"vms\""));
    }

    #[test]
    fn basic_only_when_nothing_else_is_offered_now_or_before() {
        let mut plain = signer(None);
        plain.challenged([BASIC].into_iter(), 0).unwrap();
        assert_eq!(plain.used(), SignIn::Basic);
        assert_eq!(plain.header("A", "b").unwrap(), "Basic dm1zOmh1bnRlcjI=");
        let mut known = signer(Some(SignIn::Digest));
        let weaker = known.challenged([BASIC].into_iter(), 0);
        assert_eq!(code(weaker), "driver.auth.weaker");
        assert_eq!(known.header("A", "b"), None);
    }

    #[test]
    fn a_wrong_password_is_sent_once() {
        let mut signer = signer(None);
        signer.challenged([DIGEST].into_iter(), 0).unwrap();
        let wrong = signer.challenged([DIGEST].into_iter(), 1);
        assert_eq!(code(wrong), "driver.auth.wrong_password");
        assert_eq!(code(signer.challenged([STALE].into_iter(), 1)), "ok");
        let twice = signer.challenged([STALE].into_iter(), 2);
        assert_eq!(code(twice), "driver.auth.wrong_password");
        signer.taken();
        assert_eq!(code(signer.challenged([DIGEST].into_iter(), 1)), "ok");
        // Never on to basic after a refused digest.
        let basic = signer.challenged([BASIC].into_iter(), 1);
        assert_eq!(code(basic), "driver.auth.wrong_password");
    }

    #[test]
    fn without_a_login_or_a_known_way() {
        let mut nobody = Signer::new(None, None);
        let missing = nobody.challenged([DIGEST].into_iter(), 0);
        assert_eq!(code(missing), "driver.auth.missing");
        let method = signer(None).challenged(["Bearer x"].into_iter(), 0);
        assert_eq!(code(method), "driver.auth.method");
    }

    #[test]
    fn the_login_does_not_come_back() {
        let signer = signer(None);
        for text in ["no hunter2 here", "Basic dm1zOmh1bnRlcjI="] {
            assert_eq!(signer.hide(text), LEFT_OUT);
        }
        assert_eq!(signer.hide("Not found"), "Not found");
    }
}
