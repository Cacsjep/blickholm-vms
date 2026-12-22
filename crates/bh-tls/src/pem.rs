//! Writes PEM text. Every file is written from the parsed certificate and key, so it holds
//! exactly what was checked and nothing else the source file carried along.

/// `der` as one PEM section.
pub(crate) fn section(label: &str, der: &[u8]) -> String {
    let mut text = format!("-----BEGIN {label}-----\n");
    let mut written = 0_usize;
    for chunk in der.chunks(3) {
        let byte = |at: usize| chunk.get(at).copied().unwrap_or(0);
        let bits = u32::from_be_bytes([0, byte(0), byte(1), byte(2)]);
        for (place, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            if written > 0 && written.is_multiple_of(64) {
                text.push('\n');
            }
            // One byte fills two characters, two bytes three, three bytes all four.
            text.push(if place <= chunk.len() {
                letter(((bits >> shift) & 63) as u8)
            } else {
                '='
            });
            written += 1;
        }
    }
    text.push_str(&format!("\n-----END {label}-----\n"));
    text
}

/// The base64 character of a value below 64.
fn letter(value: u8) -> char {
    char::from(match value {
        0..=25 => b'A' + value,
        26..=51 => b'a' + (value - 26),
        52..=61 => b'0' + (value - 52),
        62 => b'+',
        _ => b'/',
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_known_base64_values() {
        for (plain, encoded) in [
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(
                section("X", plain.as_bytes()),
                format!("-----BEGIN X-----\n{encoded}\n-----END X-----\n")
            );
        }
        assert!(section("X", &[0xfb, 0xff, 0xbf]).contains("\n+/+/\n"));
    }

    #[test]
    fn breaks_lines_after_64_characters() {
        let lengths = |bytes: usize| {
            let text = section("X", &vec![0; bytes]);
            text.lines()
                .filter(|line| !line.starts_with('-'))
                .map(str::len)
                .collect::<Vec<_>>()
        };
        assert_eq!(lengths(48), [64]);
        assert_eq!(lengths(49), [64, 4]);
        assert_eq!(lengths(100), [64, 64, 8]);
    }
}
