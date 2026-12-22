//! A reader for the one kind of JSON the language files are: a flat object of strings. Anything
//! else is refused with its line.

use std::iter::Peekable;
use std::str::Chars;

/// Keys and texts in the order they stand in the file.
pub fn flat_object(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut reader = Reader {
        chars: text
            .strip_prefix('\u{FEFF}')
            .unwrap_or(text)
            .chars()
            .peekable(),
        line: 1,
    };
    reader
        .object()
        .map_err(|what| format!("Line {}: {what}.", reader.line))
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    line: usize,
}

impl Reader<'_> {
    fn object(&mut self) -> Result<Vec<(String, String)>, String> {
        let mut entries: Vec<(String, String)> = Vec::new();
        self.expect('{')?;
        if !self.takes('}') {
            loop {
                let key = self.string()?;
                self.expect(':')?;
                let value = self.string()?;
                if entries.iter().any(|(known, _)| *known == key) {
                    return Err(format!("the key `{key}` stands twice"));
                }
                entries.push((key, value));
                if self.takes('}') {
                    break;
                }
                self.expect(',')?;
            }
        }
        self.skip_blank();
        match self.chars.peek() {
            None => Ok(entries),
            Some(_) => Err("nothing may follow the object".to_owned()),
        }
    }

    fn next(&mut self) -> Option<char> {
        let c = self.chars.next();
        if c == Some('\n') {
            self.line += 1;
        }
        c
    }

    fn skip_blank(&mut self) {
        while matches!(self.chars.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.next();
        }
    }

    fn takes(&mut self, wanted: char) -> bool {
        self.skip_blank();
        let found = self.chars.peek() == Some(&wanted);
        if found {
            self.next();
        }
        found
    }

    fn expect(&mut self, wanted: char) -> Result<(), String> {
        if self.takes(wanted) {
            Ok(())
        } else {
            Err(format!("`{wanted}` was expected"))
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut text = String::new();
        loop {
            match self.next() {
                Some('"') => return Ok(text),
                Some('\\') => text.push(self.escape()?),
                Some(c) if c >= ' ' => text.push(c),
                _ => return Err("the string is not closed on its line".to_owned()),
            }
        }
    }

    /// What stands after a backslash.
    fn escape(&mut self) -> Result<char, String> {
        let bad = || "the string holds an escape that JSON does not know".to_owned();
        Ok(match self.next().ok_or_else(bad)? {
            c @ ('"' | '\\' | '/') => c,
            'b' => '\u{8}',
            'f' => '\u{C}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let mut code = self.four_digits().ok_or_else(bad)?;
                // A character above U+FFFF is written as two halves.
                if (0xD800..0xDC00).contains(&code) {
                    let second = (self.next() == Some('\\') && self.next() == Some('u'))
                        .then(|| self.four_digits())
                        .flatten()
                        .filter(|low| (0xDC00..0xE000).contains(low))
                        .ok_or_else(bad)?;
                    code = 0x10000 + ((code - 0xD800) << 10) + (second - 0xDC00);
                }
                char::from_u32(code).ok_or_else(bad)?
            }
            _ => return Err(bad()),
        })
    }

    fn four_digits(&mut self) -> Option<u32> {
        let mut code = 0;
        for _ in 0..4 {
            code = code * 16 + self.next()?.to_digit(16)?;
        }
        Some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::flat_object;

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_owned(), value.to_owned())
    }

    #[test]
    fn a_flat_object_of_strings_is_read_with_its_escapes() {
        let text = "\u{FEFF}{\r\n  \"a.b\": \"x \\\"y\\\" \\\\ \\/ \\n \\u00e4 \\ud83d\\ude00\",\n\
                    \"c\": \"\"\n}\n";
        let expected = vec![
            pair("a.b", "x \"y\" \\ / \n \u{E4} \u{1F600}"),
            pair("c", ""),
        ];
        assert_eq!(flat_object(text), Ok(expected));
        assert_eq!(flat_object(" { } "), Ok(Vec::new()));
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [
            "",
            "[]",
            "\"a\"",
            "{\"a\": 1}",
            "{\"a\": {}}",
            "{\"a\": \"b\",}",
            "{\"a\": \"b\"} x",
            "{\"a\": \"b\" \"c\": \"d\"}",
            "{\"a\": \"b\", \"a\": \"c\"}",
            "{\"a\": \"b\nc\"}",
            "{\"a\": \"\\x\"}",
            "{\"a\": \"\\u12\"}",
            "{\"a\": \"\\ud800\"}",
            "{\"a\": \"b",
        ] {
            assert!(flat_object(bad).is_err(), "{bad}");
        }
        let line = flat_object("{\n\"a\": 1}");
        assert!(line.is_err_and(|text| text.starts_with("Line 2:")));
    }
}
