//! The messages of MCP, as plain functions over values: JSON-RPC over "streamable HTTP", one
//! request and one answer. Only what a server with tools needs is here.
//!
//! Two kinds of clients are served. Since 2026-07-28 every request says its version itself and
//! repeats some of its values in headers; before that a client began with `initialize`. Nothing
//! is remembered between two requests of either kind.

use serde_json::{Map, Value as Json, json};

/// The version in which every request stands for itself.
const MODERN: &str = "2026-07-28";
/// The versions with `initialize`, the newest first. Older ones may send several messages at
/// once, which is not read here.
const LEGACY: [&str; 2] = ["2025-11-25", "2025-06-18"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const ABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const NOT_JSON: i32 = -32700;
const BAD_REQUEST: i32 = -32600;
const NO_METHOD: i32 = -32601;
pub(crate) const BAD_PARAMS: i32 = -32602;
const OTHER_HEADER: i32 = -32020;
const OTHER_VERSION: i32 = -32022;

/// How long a client may keep a list of tools. A new right shows after that time.
const KEEP_MS: u32 = 60_000;

/// The headers that count.
#[derive(Default)]
pub(crate) struct Headers<'a> {
    pub version: Option<&'a str>,
    pub method: Option<&'a str>,
    pub name: Option<&'a str>,
}

/// An answer: the status of HTTP and the body.
#[derive(Debug, PartialEq)]
pub(crate) struct Reply {
    pub status: u16,
    pub body: Json,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Message {
    /// It wants no answer.
    Notice,
    Request(Request),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    id: Json,
    is_modern: bool,
    pub ask: Ask,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Ask {
    /// The beginning of an older client, with the version to go on with.
    Initialize(&'static str),
    Discover,
    Ping,
    /// The tools after the one with this name.
    List(Option<String>),
    /// It has no secret of its own; the arguments may hold one.
    Call {
        name: String,
        arguments: Json,
    },
}

pub(crate) fn read(headers: &Headers<'_>, body: &[u8]) -> Result<Message, Reply> {
    let Ok(body) = serde_json::from_slice::<Json>(body) else {
        return Err(error(400, &Json::Null, NOT_JSON, "The body is not JSON."));
    };
    let bad = |text: &str| Err(error(400, &Json::Null, BAD_REQUEST, text));
    let Json::Object(mut body) = body else {
        return bad("The body must be one JSON-RPC message, not a list of them.");
    };
    if body.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        return bad("The message must say \"jsonrpc\": \"2.0\".");
    }
    let Some(Json::String(method)) = body.remove("method") else {
        return bad("The message has no method.");
    };
    let Some(id) = body.remove("id") else {
        return Ok(Message::Notice);
    };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return bad("The id of the message must be a text or a whole number.");
    }
    let params = match body.remove("params") {
        None => Map::new(),
        Some(Json::Object(params)) => params,
        Some(_) => return Err(error(400, &id, BAD_PARAMS, "The params must be an object.")),
    };
    let is_modern = check_version(headers, &id, &method, &params)?;
    let ask = match (method.as_str(), is_modern) {
        ("initialize", false) => {
            let wanted = params.get("protocolVersion").and_then(Json::as_str);
            let known = LEGACY.into_iter().find(|known| Some(*known) == wanted);
            Ask::Initialize(known.unwrap_or(LEGACY[0]))
        }
        ("ping", false) => Ask::Ping,
        ("server/discover", true) => Ask::Discover,
        ("tools/list", _) => {
            let after = params.get("cursor").and_then(Json::as_str);
            Ask::List(after.map(str::to_owned))
        }
        ("tools/call", _) => call(&id, params)?,
        _ => {
            let status = if is_modern { 404 } else { 200 };
            return Err(error(status, &id, NO_METHOD, "Method not found"));
        }
    };
    Ok(Message::Request(Request { id, is_modern, ask }))
}

fn call(id: &Json, mut params: Map<String, Json>) -> Result<Ask, Reply> {
    let Some(Json::String(name)) = params.remove("name") else {
        let text = "The params must say the name of the tool.";
        return Err(error(400, id, BAD_PARAMS, text));
    };
    let arguments = params.remove("arguments").unwrap_or_else(|| json!({}));
    Ok(Ask::Call { name, arguments })
}

/// Whether the request says its version itself. If so, its headers have to say the same as its
/// body, because something on the way may have decided by them.
fn check_version(
    headers: &Headers<'_>,
    id: &Json,
    method: &str,
    params: &Map<String, Json>,
) -> Result<bool, Reply> {
    let meta = params.get("_meta").and_then(Json::as_object);
    let Some(version) = meta.and_then(|meta| meta.get(VERSION_KEY)) else {
        return match headers.version {
            Some(MODERN) => {
                let text = format!("The params must say {VERSION_KEY} in their _meta.");
                Err(error(400, id, BAD_PARAMS, &text))
            }
            Some(said) if method != "initialize" && !LEGACY.contains(&said) => {
                Err(other_version(id, said))
            }
            _ => Ok(false),
        };
    };
    let Some(version) = version.as_str() else {
        let text = format!("{VERSION_KEY} must be a text.");
        return Err(error(400, id, BAD_PARAMS, &text));
    };
    let same = |header: &str, found: Option<&str>, wanted: Option<&str>| {
        if found == wanted {
            return Ok(());
        }
        let text = format!("Header mismatch: {header} does not say the same as the body.");
        Err(error(400, id, OTHER_HEADER, &text))
    };
    same("MCP-Protocol-Version", headers.version, Some(version))?;
    if version != MODERN {
        return Err(other_version(id, version));
    }
    if !meta.is_some_and(|meta| meta.get(ABILITIES_KEY).is_some_and(Json::is_object)) {
        let text = format!("The params must say {ABILITIES_KEY} in their _meta.");
        return Err(error(400, id, BAD_PARAMS, &text));
    }
    same("Mcp-Method", headers.method, Some(method))?;
    if method == "tools/call" {
        let name = params.get("name").and_then(Json::as_str);
        same("Mcp-Name", headers.name, name)?;
    }
    Ok(true)
}

fn other_version(id: &Json, said: &str) -> Reply {
    let said: String = said.chars().take(100).collect();
    let mut reply = error(400, id, OTHER_VERSION, "Unsupported protocol version");
    let supported = json!([MODERN, LEGACY[0], LEGACY[1]]);
    reply.body["error"]["data"] = json!({ "supported": supported, "requested": said });
    reply
}

fn error(status: u16, id: &Json, code: i32, text: &str) -> Reply {
    let error = json!({ "code": code, "message": text });
    Reply {
        status,
        body: json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    }
}

impl Request {
    /// The answer with this result, which is an object.
    pub(crate) fn answer(&self, mut result: Json) -> Reply {
        if self.is_modern {
            result["resultType"] = json!("complete");
            result["_meta"] = json!({ SERVER_KEY: server_info() });
            if matches!(self.ask, Ask::Discover | Ask::List(_)) {
                result["ttlMs"] = json!(KEEP_MS);
                // Which tools there are depends on the key.
                result["cacheScope"] = json!("private");
            }
        }
        Reply {
            status: 200,
            body: json!({ "jsonrpc": "2.0", "id": self.id, "result": result }),
        }
    }

    pub(crate) fn error(&self, code: i32, text: &str) -> Reply {
        error(200, &self.id, code, text)
    }

    /// The service cannot answer now.
    pub(crate) fn failed(&self, text: &str) -> Reply {
        error(200, &self.id, -32603, text)
    }
}

/// What `initialize` answers.
pub(crate) fn welcome(version: &str, instructions: &str) -> Json {
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": server_info(),
        "instructions": instructions,
    })
}

/// What `server/discover` answers.
pub(crate) fn discovered(instructions: &str) -> Json {
    json!({
        "supportedVersions": [MODERN, LEGACY[0], LEGACY[1]],
        "capabilities": { "tools": {} },
        "instructions": instructions,
    })
}

fn server_info() -> Json {
    json!({
        "name": "blickholm-vms",
        "title": "Blickholm VMS",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests;
