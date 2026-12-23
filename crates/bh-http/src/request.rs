//! What a handler is given.

use std::fmt;

use bh_model::user::User;
use hyper::HeaderMap;
use hyper::body::Bytes;
use serde::de::DeserializeOwned;

use crate::access::Caller;
use crate::response::Response;
use crate::session;

/// The methods a route can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Method {
    /// Reads and changes nothing.
    Get,
    /// Creates something or starts an action.
    Post,
    /// Replaces something.
    Put,
    /// Removes something.
    Delete,
}

impl Method {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "GET" => Some(Self::Get),
            "POST" => Some(Self::Post),
            "PUT" => Some(Self::Put),
            "DELETE" => Some(Self::Delete),
            _ => None,
        }
    }
}

/// The name as it is written in HTTP.
impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        })
    }
}

/// One request, read to its end, from a caller who may call the route.
#[derive(Debug)]
pub struct Request {
    pub(crate) method: Method,
    pub(crate) path: String,
    pub(crate) values: Vec<(String, String)>,
    pub(crate) query: Vec<(String, String)>,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
    pub(crate) caller: Caller,
    pub(crate) user: Option<User>,
}

impl Request {
    /// The method, which is the route's.
    pub fn method(&self) -> Method {
        self.method
    }

    /// The path as it was sent, not decoded and without the query.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The decoded value of a `{name}` segment; `None` when the route's path has no such name.
    pub fn value(&self, name: &str) -> Option<&str> {
        first(&self.values, name)
    }

    /// The first value of this name in the query, decoded.
    pub fn query(&self, name: &str) -> Option<&str> {
        first(&self.query, name)
    }

    /// Every name and value of the query, decoded, in the order they were sent.
    pub fn query_pairs(&self) -> &[(String, String)] {
        &self.query
    }

    /// A header by its name in any case; `None` when it is missing or is not plain ASCII text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// The value of the first cookie with this name.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        session::cookie(&self.headers, name)
    }

    /// The body, at most [`crate::MAX_BODY`] bytes.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Reads the body as JSON. The error is a finished 400 answer with a sentence, so a handler
    /// that returns `Result<Response, Response>` can pass it on with `?`.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Response> {
        serde_json::from_slice(&self.body).map_err(|broken| {
            // The text can repeat a value of the body, and that can be a megabyte long.
            let reason: String = broken.to_string().chars().take(200).collect();
            Response::error(
                400,
                "http.bad_json",
                format!("The body of the request is not the JSON this route expects: {reason}."),
            )
            .with_value("reason", reason)
        })
    }

    /// Refuses what a page of another server asks for in a browser. The router does this for
    /// [`crate::Access::User`]; an open route that knows its callers in its own way asks here.
    pub fn check_page(&self) -> Result<(), Response> {
        session::check_page(&self.headers)
    }

    /// Who sent the request.
    pub fn caller(&self) -> &Caller {
        &self.caller
    }

    /// Who is signed in: always there in an [`crate::Access::User`] route, and in any other one
    /// over the network when the request carries the cookie of a session.
    pub fn user(&self) -> Option<&User> {
        self.user.as_ref()
    }
}

fn first<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, value)| value.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(body: &'static str) -> Request {
        let mut headers = HeaderMap::new();
        headers.insert("x-one", "yes".parse().unwrap());
        headers.insert("cookie", "a=1; b=2".parse().unwrap());
        Request {
            method: Method::Post,
            path: "/a/7".to_owned(),
            values: vec![("id".to_owned(), "7".to_owned())],
            query: vec![
                ("q".to_owned(), "1".to_owned()),
                ("q".to_owned(), "2".to_owned()),
            ],
            headers,
            body: Bytes::from_static(body.as_bytes()),
            caller: Caller::Local { admin: false },
            user: None,
        }
    }

    #[test]
    fn values_query_and_headers_are_found_by_name() {
        let request = request("");
        assert_eq!(request.value("id"), Some("7"));
        assert_eq!(request.value("other"), None);
        assert_eq!(request.query("q"), Some("1"));
        assert_eq!(request.query_pairs().len(), 2);
        assert_eq!(request.header("X-One"), Some("yes"));
        assert_eq!(request.header("not a header"), None);
        assert_eq!(request.cookie("b"), Some("2"));
        assert_eq!(request.cookie("c"), None);
    }

    #[test]
    fn json_is_read_or_refused_with_400() {
        assert_eq!(request("[1,2]").json::<Vec<u8>>().unwrap(), [1, 2]);
        for bad in ["", "[1", "[1] x", "\"text\"", "[300]"] {
            let refusal = request(bad).json::<Vec<u8>>().unwrap_err();
            assert_eq!(refusal.status(), 400, "{bad}");
        }
    }

    #[test]
    fn methods_go_through_their_text() {
        for method in [Method::Get, Method::Post, Method::Put, Method::Delete] {
            assert_eq!(Method::parse(&method.to_string()), Some(method));
        }
        assert_eq!(Method::parse("get"), None);
        assert_eq!(Method::parse("TRACE"), None);
    }
}
