//! Blanks secrets in text that came from outside, before it is logged.

const NAMES: [&str; 4] = ["password=", "token=", "secret=", "key="];
const MASK: &str = "***";

/// Returns `text` with these replaced by `***`: the value after `password=`, `token=`,
/// `secret=` or `key=` (up to `&`, a space, a quote or the line end; a value in quotes up to
/// the closing quote), and the value of an `Authorization:` header up to the line end. The
/// names are found in any case of the letters, also inside longer names such as `api_key=`.
pub fn scrub(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(&character) = characters.get(at) {
        match secret_at(&characters, at) {
            Some((start, end)) => {
                clean.extend(characters.get(at..start).into_iter().flatten());
                clean.push_str(MASK);
                at = end;
            }
            None => {
                clean.push(character);
                at += 1;
            }
        }
    }
    clean
}

/// Where the secret begins and ends, when a name that announces one starts at `at`.
fn secret_at(text: &[char], at: usize) -> Option<(usize, usize)> {
    if let Some(after) = NAMES.iter().find_map(|name| after_word(text, at, name)) {
        return value(text, after);
    }
    header_value(text, after_word(text, at, "authorization")?)
}

/// The position behind `word`, when it stands at `at` in any case of the letters.
fn after_word(text: &[char], at: usize, word: &str) -> Option<usize> {
    word.chars().try_fold(at, |position, expected| {
        text.get(position)
            .filter(|found| found.eq_ignore_ascii_case(&expected))
            .map(|_| position + 1)
    })
}

/// The value behind a `=`.
fn value(text: &[char], from: usize) -> Option<(usize, usize)> {
    let mut quote_at = from;
    while text.get(quote_at) == Some(&'\\') {
        quote_at += 1;
    }
    let (start, end) = match text.get(quote_at) {
        // A value in quotes may hold spaces and `&`. With a backslash before the opening
        // quote (text that was quoted once already) the next quote closes it.
        Some(&quote @ ('"' | '\'')) => {
            let escaped = quote_at > from;
            let start = quote_at + 1;
            let mut end = start;
            while let Some(&character) = text.get(end) {
                let next = text.get(end + 1);
                match character {
                    '\r' | '\n' => break,
                    c if c == quote => break,
                    '\\' if escaped && next == Some(&quote) => break,
                    '\\' if !escaped && !matches!(next, None | Some('\r' | '\n')) => end += 2,
                    _ => end += 1,
                }
            }
            (start, end)
        }
        _ => (
            from,
            end_of(text, from, |c| {
                matches!(c, '&' | ' ' | '"' | '\'' | '\r' | '\n')
            }),
        ),
    };
    (end > start).then_some((start, end))
}

/// The value behind the header name. Quotes before the colon are passed over, so that a
/// header printed as `"authorization": "..."` is caught as well.
fn header_value(text: &[char], from: usize) -> Option<(usize, usize)> {
    let colon = end_of(text, from, |c| !matches!(c, '"' | '\'' | '\\' | ' ' | '\t'));
    if text.get(colon) != Some(&':') {
        return None;
    }
    let start = end_of(text, colon + 1, |c| !matches!(c, ' ' | '\t'));
    let end = end_of(text, start, |c| matches!(c, '\r' | '\n'));
    (end > start).then_some((start, end))
}

/// The first position from `from` on where `stops` holds, or the end of the text.
fn end_of(text: &[char], from: usize, stops: impl Fn(char) -> bool) -> usize {
    let mut end = from;
    while text.get(end).is_some_and(|&c| !stops(c)) {
        end += 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blanks_each_name_in_any_case() {
        assert_eq!(scrub("password=hunter2"), "password=***");
        assert_eq!(scrub("PassWord=hunter2"), "PassWord=***");
        assert_eq!(scrub("TOKEN=abc"), "TOKEN=***");
        assert_eq!(scrub("Secret=abc"), "Secret=***");
        assert_eq!(scrub("api_KEY=abc"), "api_KEY=***");
    }

    #[test]
    fn stops_at_the_end_of_the_value() {
        assert_eq!(
            scrub("/a?token=abc&user=bo key=k1 x"),
            "/a?token=***&user=bo key=*** x"
        );
        assert_eq!(scrub("key=abc\nnext"), "key=***\nnext");
        assert_eq!(scrub("url 'x?key=abc' failed"), "url 'x?key=***' failed");
    }

    #[test]
    fn a_quoted_value_does_not_get_through() {
        assert_eq!(scrub("password=\"a b&c\" ok"), "password=\"***\" ok");
        assert_eq!(scrub("password='a b' ok"), "password='***' ok");
        assert_eq!(scrub(r#"password="a\"b c" ok"#), r#"password="***" ok"#);
        assert_eq!(scrub(r#"password=\"a b\" ok"#), r#"password=\"***\" ok"#);
        assert_eq!(scrub("password=\"never closed"), "password=\"***");
    }

    #[test]
    fn other_tricks_do_not_get_a_value_through() {
        assert_eq!(scrub("password=password=abc"), "password=***");
        assert_eq!(scrub("key=a\ttail"), "key=***");
        assert_eq!(scrub("key=a;b,c%26d"), "key=***");
        assert_eq!(scrub("é token=ü€ é"), "é token=*** é");
        assert_eq!(scrub("token=a&token=b"), "token=***&token=***");
    }

    #[test]
    fn blanks_the_authorization_header_to_the_line_end() {
        assert_eq!(
            scrub("Authorization: Bearer a.b c\r\nHost: x"),
            "Authorization: ***\r\nHost: x"
        );
        assert_eq!(scrub("AUTHORIZATION:Basic Zm9v"), "AUTHORIZATION:***");
        assert_eq!(
            scrub("Proxy-Authorization :\t x"),
            "Proxy-Authorization :\t ***"
        );
        let printed = scrub(r#"{"authorization": "Bearer abc"}"#);
        assert!(!printed.contains("abc"), "{printed}");
    }

    #[test]
    fn leaves_other_text_alone() {
        for text in [
            "",
            "the authorization failed",
            "password= ",
            "Authorization:",
            "no secrets here: a=b",
        ] {
            assert_eq!(scrub(text), text);
        }
    }
}
