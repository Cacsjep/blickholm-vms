//! Reads what a device offers to sign in with. The header comes from outside: whatever is in
//! it, the answer is a list, possibly empty.

use super::Algorithm;

/// Longer headers are cut, further challenges are left out.
const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_CHALLENGES: usize = 16;

/// One digest challenge we can answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub(super) realm: String,
    pub(super) nonce: String,
    pub(super) opaque: Option<String>,
    pub(super) algorithm: Algorithm,
    /// Whether the device named the algorithm. If not, it is MD5.
    pub(super) named: bool,
    /// The `-sess` form.
    pub(super) session: bool,
    /// Whether the device offers `auth`. If not, it is of the time before RFC 2617.
    pub(super) qop: bool,
    stale: bool,
}

impl Challenge {
    /// The password was right and only the nonce is used up: sign again with this challenge.
    /// Without it, a 401 to a signed question means that the login is wrong.
    pub fn is_stale(&self) -> bool {
        self.stale
    }
}

/// All ways a device offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offers {
    /// The strongest first.
    pub digest: Vec<Challenge>,
    pub basic: bool,
    /// What we do not know, for the message about it.
    pub other: Vec<String>,
}

struct Raw {
    scheme: String,
    parameters: Vec<(String, String)>,
}

/// `headers` are the values of all `WWW-Authenticate` headers of an answer.
pub fn offers<'a>(headers: impl IntoIterator<Item = &'a str>) -> Offers {
    let mut offers = Offers::default();
    for raw in headers.into_iter().flat_map(split).take(MAX_CHALLENGES) {
        if raw.scheme.eq_ignore_ascii_case("basic") {
            offers.basic = true;
        } else if raw.scheme.eq_ignore_ascii_case("digest") {
            match digest(&raw) {
                Ok(challenge) => offers.digest.push(challenge),
                Err(name) => offers.other.push(name),
            }
        } else {
            offers.other.push(raw.scheme);
        }
    }
    offers
        .digest
        .sort_by_key(|challenge| std::cmp::Reverse(challenge.algorithm));
    offers
}

/// The error is the name of what we cannot answer.
fn digest(raw: &Raw) -> Result<Challenge, String> {
    let find = |name: &str| {
        raw.parameters
            .iter()
            .find(|(given, _)| given.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let named = find("algorithm");
    let (algorithm, session) = match named.unwrap_or("MD5").to_ascii_uppercase().as_str() {
        "MD5" => (Algorithm::Md5, false),
        "MD5-SESS" => (Algorithm::Md5, true),
        "SHA-256" => (Algorithm::Sha256, false),
        "SHA-256-SESS" => (Algorithm::Sha256, true),
        other => return Err(format!("digest with {other}")),
    };
    let qop = match find("qop") {
        None => false,
        Some(list) if list.trim().is_empty() => false,
        Some(list) => {
            if !list
                .split(',')
                .any(|one| one.trim().eq_ignore_ascii_case("auth"))
            {
                return Err(format!("digest with {list}"));
            }
            true
        }
    };
    let (Some(realm), Some(nonce)) = (find("realm"), find("nonce")) else {
        return Err("incomplete digest".to_owned());
    };
    Ok(Challenge {
        realm: realm.to_owned(),
        nonce: nonce.to_owned(),
        opaque: find("opaque").map(str::to_owned),
        algorithm,
        named: named.is_some(),
        session,
        qop,
        stale: find("stale").is_some_and(|value| value.eq_ignore_ascii_case("true")),
    })
}

/// A comma stands both between challenges and between the parameters of one. A word without a
/// `=` behind it that begins the header or follows a comma is the next scheme.
fn split(header: &str) -> Vec<Raw> {
    let mut found: Vec<Raw> = Vec::new();
    let mut rest = header.get(..MAX_HEADER_BYTES).unwrap_or(header);
    if rest.len() > MAX_HEADER_BYTES {
        return found;
    }
    let mut may_begin = true;
    loop {
        rest = rest.trim_start();
        if let Some(behind) = rest.strip_prefix(',') {
            may_begin = true;
            rest = behind;
            continue;
        }
        let (word, behind) = token(rest);
        if word.is_empty() {
            // Not a word, such as the rest of another scheme's token: go on behind it.
            let mut characters = rest.chars();
            if characters.next().is_none() {
                return found;
            }
            rest = characters.as_str();
            continue;
        }
        if let Some(value) = behind.trim_start().strip_prefix('=') {
            let (value, behind) = read_value(value.trim_start());
            if let Some(raw) = found.last_mut() {
                raw.parameters.push((word.to_owned(), value));
            }
            rest = behind;
        } else {
            if may_begin {
                found.push(Raw {
                    scheme: word.to_owned(),
                    parameters: Vec::new(),
                });
            }
            rest = behind;
        }
        may_begin = false;
    }
}

fn token(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)))
        .unwrap_or(text.len());
    text.split_at(end)
}

/// A word, or a text in quotes in which a backslash keeps the next character. Quotes that are
/// not closed end with the header.
fn read_value(text: &str) -> (String, &str) {
    let Some(quoted) = text.strip_prefix('"') else {
        // Some devices leave out quotes that belong there.
        let end = text
            .find(|c: char| c == ',' || c.is_whitespace())
            .unwrap_or(text.len());
        let (word, rest) = text.split_at(end);
        return (word.to_owned(), rest);
    };
    let mut value = String::new();
    let mut characters = quoted.chars();
    while let Some(c) = characters.next() {
        match c {
            '"' => break,
            '\\' => value.extend(characters.next()),
            c => value.push(c),
        }
    }
    (value, characters.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_challenges_in_one_header_are_told_apart() {
        let offers = offers([
            "Basic realm=\"a, b\", Digest realm=\"r\\\"1\", nonce=n/1==, stale=TRUE, \
             digest realm=\"r2\" , nonce = \"n2\", algorithm=\"sha-256\", qop=\"auth-int, auth\"",
            "Negotiate YII/abc==, Digest realm=\"r3\", nonce=\"n3\", algorithm=SHA-512-256",
        ]);
        assert!(offers.basic);
        assert_eq!(offers.other, ["Negotiate", "digest with SHA-512-256"]);
        let [strong, old] = offers.digest.as_slice() else {
            panic!("{offers:?}");
        };
        assert_eq!(strong.algorithm, Algorithm::Sha256);
        assert_eq!((strong.realm.as_str(), strong.nonce.as_str()), ("r2", "n2"));
        assert!(strong.qop && strong.named && !strong.stale);
        assert_eq!((old.realm.as_str(), old.nonce.as_str()), ("r\"1", "n/1=="));
        assert!(!old.qop && !old.named && old.is_stale());
    }

    #[test]
    fn what_we_cannot_answer_is_no_challenge() {
        for header in [
            "Digest",
            "Digest realm=\"r\"",
            "Digest nonce=\"n\"",
            "Digest realm=\"r\", nonce=\"n\", qop=\"auth-int\"",
            "Digest realm=\"r\", nonce=\"n\", algorithm=TOKEN",
        ] {
            let offers = offers([header]);
            assert!(offers.digest.is_empty(), "{header}");
            assert_eq!(offers.other.len(), 1, "{header}");
        }
    }

    #[test]
    fn broken_headers_end_without_a_panic() {
        let whole = "Digest realm=\"é\\\"\", nonce=\"n\", qop=\"auth\", =, \"x\" ;, Basic";
        for end in (0..=whole.len()).filter(|end| whole.is_char_boundary(*end)) {
            offers([&whole[..end]]);
            offers([&whole[end..]]);
        }
        assert_eq!(offers([""]), Offers::default());
        assert_eq!(offers(["=,=\"\\"]), Offers::default());
    }

    #[test]
    fn sizes_have_an_upper_end() {
        let many = "Digest realm=r, nonce=n, ".repeat(100);
        assert_eq!(offers([many.as_str()]).digest.len(), MAX_CHALLENGES);
        let long = format!("Digest realm=r, nonce={}", "é".repeat(MAX_HEADER_BYTES));
        let read = offers([long.as_str()]);
        assert!(
            read.digest
                .iter()
                .all(|one| one.nonce.len() <= MAX_HEADER_BYTES)
        );
    }
}
