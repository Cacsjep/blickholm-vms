use super::*;

fn asked(headers: &Headers<'_>, body: &Json) -> Result<Request, Reply> {
    match read(headers, body.to_string().as_bytes())? {
        Message::Request(request) => Ok(request),
        Message::Notice => panic!("it is a notice"),
    }
}

fn code(refused: Result<Request, Reply>) -> (u16, i64) {
    let reply = refused.unwrap_err();
    (reply.status, reply.body["error"]["code"].as_i64().unwrap())
}

/// A request of today, with its headers.
fn modern(method: &str, more: &Json) -> Json {
    let mut params = more.clone();
    params["_meta"] = json!({ VERSION_KEY: MODERN, ABILITIES_KEY: {} });
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn said<'a>(method: &'a str, name: Option<&'a str>) -> Headers<'a> {
    Headers {
        version: Some(MODERN),
        method: Some(method),
        name,
    }
}

#[test]
fn a_request_of_today_stands_for_itself() {
    let body = modern("tools/call", &json!({ "name": "system_show" }));
    let headers = said("tools/call", Some("system_show"));
    let request = asked(&headers, &body).unwrap();
    let wanted = Ask::Call {
        name: "system_show".to_owned(),
        arguments: json!({}),
    };
    assert_eq!(request.ask, wanted);
    let answer = request.answer(json!({ "content": [] }));
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body["id"], 1);
    assert_eq!(answer.body["result"]["resultType"], "complete");
    assert!(answer.body["result"].get("ttlMs").is_none());

    let body = modern("tools/list", &json!({ "cursor": "a_b" }));
    let request = asked(&said("tools/list", None), &body).unwrap();
    assert_eq!(request.ask, Ask::List(Some("a_b".to_owned())));
    let answer = request.answer(json!({ "tools": [] }));
    assert_eq!(answer.body["result"]["cacheScope"], "private");

    let body = modern("server/discover", &json!({}));
    let request = asked(&said("server/discover", None), &body).unwrap();
    assert_eq!(request.ask, Ask::Discover);
}

#[test]
fn headers_that_say_something_else_are_refused() {
    let body = modern("tools/call", &json!({ "name": "system_show" }));
    for headers in [
        Headers::default(),
        said("tools/list", Some("system_show")),
        said("tools/call", Some("server_remove")),
        said("tools/call", None),
    ] {
        assert_eq!(code(asked(&headers, &body)), (400, OTHER_HEADER.into()));
    }
}

#[test]
fn a_version_that_is_not_known_is_told_the_known_ones() {
    let mut body = modern("tools/list", &json!({}));
    body["params"]["_meta"][VERSION_KEY] = json!("1900-01-01");
    let headers = Headers {
        version: Some("1900-01-01"),
        ..Headers::default()
    };
    let reply = asked(&headers, &body).unwrap_err();
    assert_eq!(reply.status, 400);
    assert_eq!(reply.body["error"]["code"], OTHER_VERSION);
    assert_eq!(reply.body["error"]["data"]["supported"][0], MODERN);
    let old = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(code(asked(&headers, &old)), (400, OTHER_VERSION.into()));
    let headers = said("tools/list", None);
    assert_eq!(code(asked(&headers, &old)), (400, BAD_PARAMS.into()));
}

#[test]
fn an_older_client_begins_with_initialize() {
    let begin = |version: &str| {
        let body = json!({ "jsonrpc": "2.0", "id": "a", "method": "initialize",
            "params": { "protocolVersion": version, "capabilities": {} } });
        asked(&Headers::default(), &body).unwrap().ask
    };
    assert_eq!(begin("2025-06-18"), Ask::Initialize("2025-06-18"));
    assert_eq!(begin("2024-11-05"), Ask::Initialize("2025-11-25"));

    let headers = Headers {
        version: Some("2025-11-25"),
        ..Headers::default()
    };
    let body = json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" });
    let request = asked(&headers, &body).unwrap();
    assert_eq!(request.ask, Ask::Ping);
    let wanted = json!({ "jsonrpc": "2.0", "id": 2, "result": {} });
    assert_eq!(request.answer(json!({})).body, wanted);
    let notice = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(read(&headers, notice), Ok(Message::Notice));
}

#[test]
fn an_unknown_method_and_what_is_no_message_are_refused() {
    let body = modern("ping", &json!({}));
    let refused = code(asked(&said("ping", None), &body));
    assert_eq!(refused, (404, NO_METHOD.into()));
    let old = json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/list" });
    let refused = code(asked(&Headers::default(), &old));
    assert_eq!(refused, (200, NO_METHOD.into()));
    for (body, code) in [
        ("{", NOT_JSON),
        ("[]", BAD_REQUEST),
        ("{}", BAD_REQUEST),
        (r#"{"jsonrpc":"2.0","id":1,"result":{}}"#, BAD_REQUEST),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            BAD_REQUEST,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[]}"#,
            BAD_PARAMS,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#,
            BAD_PARAMS,
        ),
    ] {
        let reply = read(&Headers::default(), body.as_bytes()).unwrap_err();
        assert_eq!(reply.status, 400, "{body}");
        assert_eq!(reply.body["error"]["code"], code, "{body}");
    }
}
