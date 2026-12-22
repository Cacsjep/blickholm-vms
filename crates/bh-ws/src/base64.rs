//! Base64, as far as the key of a handshake needs it.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// These bytes as base64.
pub fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for group in bytes.chunks(3) {
        let at = |index: usize| u32::from(group.get(index).copied().unwrap_or(0));
        let bits = (at(0) << 16) | (at(1) << 8) | at(2);
        for (place, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            // One byte makes two characters, two make three; the rest is filled up.
            let sign = if place <= group.len() {
                ALPHABET.get(((bits >> shift) & 63) as usize)
            } else {
                None
            };
            text.push(char::from(sign.copied().unwrap_or(b'=')));
        }
    }
    text
}

/// Whether this is a key: 16 bytes in base64.
pub fn is_key(text: &str) -> bool {
    text.len() == 24
        && text
            .strip_suffix("==")
            .is_some_and(|key| key.bytes().all(|sign| ALPHABET.contains(&sign)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_those_of_the_rfc() {
        for (plain, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), text);
        }
    }

    #[test]
    fn a_key_is_16_bytes() {
        assert!(is_key(&base64(&[7; 16])));
        for wrong in [
            "",
            "dGhl",
            "dGhlIHNhbXBsZSBub25jZQ=!",
            "dGhlIHNhbXBsZSBub25j!Q==",
        ] {
            assert!(!is_key(wrong), "{wrong}");
        }
        assert!(!is_key(&base64(&[7; 17])));
    }
}
