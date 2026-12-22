//! Reading the path and the query of a request, and matching a path against a route's pattern.
//! Plain functions over text that a stranger chose.

const MAX_SEGMENTS: usize = 32;
const MAX_PAIRS: usize = 64;

/// The decoded segments of a request path, or `None` when the path is not acceptable.
pub(crate) fn segments(path: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    for piece in path.strip_prefix('/')?.split('/') {
        if found.len() == MAX_SEGMENTS {
            return None;
        }
        let segment = decode(piece, false)?;
        // Looked at after decoding: `%2e%2e` and `%2f` are the usual ways around such a rule.
        let hostile = segment == "."
            || segment == ".."
            || segment
                .chars()
                .any(|c| c == '/' || c == '\\' || c.is_control());
        if hostile {
            return None;
        }
        found.push(segment);
    }
    Some(found)
}

/// The decoded name and value pairs of a query, or `None` when it is not acceptable.
pub(crate) fn pairs(query: &str) -> Option<Vec<(String, String)>> {
    let mut found = Vec::new();
    for piece in query.split('&').filter(|piece| !piece.is_empty()) {
        if found.len() == MAX_PAIRS {
            return None;
        }
        let (name, value) = piece.split_once('=').unwrap_or((piece, ""));
        found.push((decode(name, true)?, decode(value, true)?));
    }
    Some(found)
}

fn decode(text: &str, plus_is_space: bool) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => {
                let high = hex(bytes.next()?)?;
                let low = hex(bytes.next()?)?;
                (high << 4) | low
            }
            b'+' if plus_is_space => b' ',
            other => other,
        });
    }
    String::from_utf8(decoded).ok()
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Literal(String),
    Value(String),
}

/// The path of a route: literal segments and `{name}` segments.
#[derive(Debug, Clone)]
pub(crate) struct Pattern(Vec<Part>);

impl Pattern {
    /// Says what is wrong with a path that a programmer wrote.
    pub(crate) fn parse(path: &str) -> Result<Self, &'static str> {
        let Some(rest) = path.strip_prefix('/') else {
            return Err("it does not start with a slash");
        };
        let mut parts: Vec<Part> = Vec::new();
        for piece in rest.split('/') {
            let name = piece
                .strip_prefix('{')
                .and_then(|piece| piece.strip_suffix('}'));
            let part = match name {
                Some(name) => Part::Value(name.to_owned()),
                None => Part::Literal(piece.to_owned()),
            };
            let (Part::Value(text) | Part::Literal(text)) = &part;
            if text.contains(['{', '}']) {
                return Err("a brace is allowed only around a whole segment");
            }
            if text.is_empty() && !rest.is_empty() {
                return Err("it has an empty segment or an empty name");
            }
            if matches!(part, Part::Value(_)) && parts.contains(&part) {
                return Err("it uses one name twice");
            }
            parts.push(part);
        }
        if parts.len() > MAX_SEGMENTS {
            return Err("it has too many segments");
        }
        Ok(Self(parts))
    }

    /// The `{name}` values when the path fits.
    pub(crate) fn matches(&self, path: &[String]) -> Option<Vec<(String, String)>> {
        if self.0.len() != path.len() {
            return None;
        }
        let mut values = Vec::new();
        for (part, segment) in self.0.iter().zip(path) {
            match part {
                Part::Literal(literal) if literal == segment => {}
                Part::Value(name) if !segment.is_empty() => {
                    values.push((name.clone(), segment.clone()));
                }
                Part::Literal(_) | Part::Value(_) => return None,
            }
        }
        Some(values)
    }

    /// Orders patterns that fit the same path: a literal goes before a `{name}`, from the left.
    pub(crate) fn rank(&self) -> Vec<bool> {
        self.0
            .iter()
            .map(|part| matches!(part, Part::Literal(_)))
            .collect()
    }

    /// Whether both fit exactly the same paths, whatever their names are.
    pub(crate) fn same_paths(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(&other.0).all(|pair| match pair {
                (Part::Literal(one), Part::Literal(two)) => one == two,
                (Part::Value(_), Part::Value(_)) => true,
                (Part::Literal(_), Part::Value(_)) | (Part::Value(_), Part::Literal(_)) => false,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pattern: &str, path: &str) -> Option<Vec<(String, String)>> {
        Pattern::parse(pattern)
            .unwrap()
            .matches(&segments(path).unwrap())
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn a_literal_path_fits_only_itself() {
        assert_eq!(values("/api/v1/state", "/api/v1/state"), Some(vec![]));
        assert_eq!(values("/", "/"), Some(vec![]));
        for other in [
            "/",
            "/api/v1",
            "/api/v1/state/",
            "/api/v1/State",
            "/api/v1/state/x",
        ] {
            assert_eq!(values("/api/v1/state", other), None, "{other}");
        }
    }

    #[test]
    fn a_name_takes_one_segment_that_is_not_empty() {
        assert_eq!(
            values("/a/{id}/b/{other}", "/a/7/b/x%20y"),
            Some(vec![pair("id", "7"), pair("other", "x y")])
        );
        assert_eq!(values("/a/{id}", "/a/"), None);
        assert_eq!(values("/a/{id}", "/a/7/8"), None);
    }

    #[test]
    fn a_literal_ranks_before_a_name() {
        let literal = Pattern::parse("/a/new").unwrap();
        let named = Pattern::parse("/a/{id}").unwrap();
        assert!(literal.rank() > named.rank());
        assert!(!literal.same_paths(&named));
        assert!(named.same_paths(&Pattern::parse("/a/{key}").unwrap()));
    }

    #[test]
    fn a_wrong_pattern_is_refused() {
        for bad in [
            "", "a", "/a//b", "/a/", "/{}", "/a{id}", "/{a}/{a}", "/{a", "/{{a}}",
        ] {
            assert!(Pattern::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hostile_paths_are_refused() {
        let bad = [
            "",
            "*",
            "a/b",
            "/a/../b",
            "/a/./b",
            "/%2e%2e/b",
            "/%2E/b",
            "/a%2fb",
            "/a%5Cb",
            "/a\\b",
            "/%00",
            "/%0a",
            "/%",
            "/%4",
            "/%zz",
            "/%+1",
            "/%ff",
            "/%c3%28",
        ];
        for path in bad {
            assert_eq!(segments(path), None, "{path}");
        }
        assert!(segments(&"/a".repeat(MAX_SEGMENTS)).is_some());
        assert!(segments(&"/a".repeat(MAX_SEGMENTS + 1)).is_none());
    }

    #[test]
    fn percent_sequences_are_decoded() {
        assert_eq!(
            segments("/%C3%A9/a+b/%41"),
            Some(vec!["é".into(), "a+b".into(), "A".into()])
        );
    }

    #[test]
    fn a_query_becomes_pairs() {
        assert_eq!(
            pairs("a=1&b=x+y%26z&&c&a=2&d=e=f"),
            Some(vec![
                pair("a", "1"),
                pair("b", "x y&z"),
                pair("c", ""),
                pair("a", "2"),
                pair("d", "e=f"),
            ])
        );
        assert_eq!(pairs(""), Some(vec![]));
        assert_eq!(pairs("a=%f"), None);
        assert_eq!(pairs("%ff=1"), None);
        assert!(pairs(&"a&".repeat(MAX_PAIRS)).is_some());
        assert!(pairs(&"a&".repeat(MAX_PAIRS + 1)).is_none());
    }
}
