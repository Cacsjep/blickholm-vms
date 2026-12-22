//! The ONVIF token (WS-UsernameToken): user, time, a random number, and a hash over these and the
//! password.

use bh_driver::Login;
use bh_media::UtcMicros;
use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};

use crate::write::escape;

const EXTENSION: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const UTILITY: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd";
const PASSWORD_DIGEST: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest";
const BASE64_BINARY: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary";

/// The header block for one question. `created` is the time by the clock of the device.
pub(crate) fn security(login: &Login, nonce: &[u8; 16], created: UtcMicros) -> String {
    let created = created.to_string();
    format!(
        "<wsse:Security xmlns:wsse=\"{EXTENSION}\" xmlns:wsu=\"{UTILITY}\" \
         s:mustUnderstand=\"1\"><wsse:UsernameToken><wsse:Username>{}</wsse:Username>\
         <wsse:Password Type=\"{PASSWORD_DIGEST}\">{}</wsse:Password>\
         <wsse:Nonce EncodingType=\"{BASE64_BINARY}\">{}</wsse:Nonce>\
         <wsu:Created>{created}</wsu:Created></wsse:UsernameToken></wsse:Security>",
        escape(&login.user),
        password_digest(nonce, &created, &login.password),
        base64(nonce),
    )
}

/// Over the raw bytes of the nonce, not over its Base64.
fn password_digest(nonce: &[u8], created: &str, password: &str) -> String {
    let mut hash = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    for part in [nonce, created.as_bytes(), password.as_bytes()] {
        hash.update(part);
    }
    base64(hash.finish().as_ref())
}

/// For basic sign-in, only where a device knows nothing better.
pub(crate) fn basic(login: &Login) -> String {
    let both = format!("{}:{}", login.user, login.password);
    format!("Basic {}", base64(both.as_bytes()))
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let group = (0..3).fold(0_u32, |group, at| {
            (group << 8) | u32::from(chunk.get(at).copied().unwrap_or(0))
        });
        for at in 0..4 {
            let six = (group >> (18 - 6 * at)) & 63;
            let letter = LETTERS.get(six as usize).filter(|_| at <= chunk.len());
            text.push(letter.map_or('=', |letter| char::from(*letter)));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_time;

    const NONCE: [u8; 16] = [
        44, 170, 136, 232, 111, 192, 138, 66, 130, 66, 179, 116, 206, 166, 69, 150,
    ];

    fn login(user: &str, password: &str) -> Login {
        Login {
            user: user.to_owned(),
            password: password.to_owned(),
        }
    }

    /// The worked example of the ONVIF Application Programmer's Guide.
    #[test]
    fn the_example_of_onvif() {
        assert_eq!(base64(&NONCE), "LKqI6G/AikKCQrN0zqZFlg==");
        assert_eq!(
            password_digest(&NONCE, "2010-09-16T07:50:45Z", "userpassword"),
            "tuOSpGlFlIXsozq4HFNeeGeFLEI="
        );
    }

    #[test]
    fn the_header_holds_all_but_the_password() {
        let created = parse_time("2010-09-16T07:50:45Z").unwrap();
        let header = security(&login("us<er", "userpassword"), &NONCE, created);
        for part in [
            ">us&lt;er<",
            ">tuOSpGlFlIXsozq4HFNeeGeFLEI=<",
            ">LKqI6G/AikKCQrN0zqZFlg==<",
            ">2010-09-16T07:50:45Z<",
        ] {
            assert!(header.contains(part), "{part}");
        }
        assert!(!header.contains("userpassword"));
    }

    #[test]
    fn basic_is_the_example_of_rfc_7617() {
        let login = login("Aladdin", "open sesame");
        assert_eq!(basic(&login), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
    }
}
