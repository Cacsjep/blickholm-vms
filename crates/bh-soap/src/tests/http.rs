use crate::address::Place;
use crate::guard::MAX_ANSWER;
use crate::http::{HttpError, Reply, reply, request};

async fn read(text: &str) -> Result<Reply, HttpError> {
    reply(&mut text.as_bytes()).await
}

async fn broken(text: &str) -> String {
    match read(text).await {
        Err(HttpError::Broken(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_three_ways_to_end_a_body() {
    for text in [
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello more",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;x=y\r\nhe\r\n3\r\nllo\r\n0\r\n\r\n",
        "HTTP/1.0 200 OK\n\nhello",
        "\r\nHTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n\r\nhello",
    ] {
        let reply = read(text).await.unwrap();
        assert_eq!((reply.status, reply.body.as_slice()), (200, &b"hello"[..]));
    }
}

#[tokio::test]
async fn every_challenge_is_kept() {
    let reply = read(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"a\",\r\n nonce=\"b\"\r\n\
         www-authenticate: Basic realm=\"a\"\r\nContent-Length: 0\r\n\r\n",
    )
    .await
    .unwrap();
    assert_eq!(
        reply.challenges,
        ["Digest realm=\"a\", nonce=\"b\"", "Basic realm=\"a\""]
    );
}

#[tokio::test]
async fn what_is_broken_or_too_large_is_refused() {
    let ok = "HTTP/1.1 200 OK\r\n";
    for (text, why) in [
        ("SSH-2.0-x\r\n\r\n".to_owned(), "not HTTP"),
        (format!("{ok}Content-Length: x\r\n\r\n"), "no number"),
        (
            format!("{ok}Content-Length: {}\r\n\r\n", MAX_ANSWER + 1),
            "2 MB",
        ),
        (
            format!("{ok}Transfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n"),
            "2 MB",
        ),
        (
            format!("{ok}Transfer-Encoding: chunked\r\n\r\nzz\r\n"),
            "no number",
        ),
        (format!("{ok}\r\n{}", "x".repeat(MAX_ANSWER + 1)), "2 MB"),
        (format!("{ok}Content-Encoding: gzip\r\n\r\n"), "compressed"),
        (format!("{ok}X: {}", "x".repeat(40_000)), "too long"),
        ("HTTP/1.1 100 Go\r\n\r\n".repeat(5), "status"),
    ] {
        let said = broken(&text).await;
        assert!(said.contains(why), "{said}");
    }
}

#[tokio::test]
async fn a_cut_answer_is_a_lost_connection() {
    for text in [
        "",
        "HTTP/1.1 200 OK\r\nContent-Le",
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
    ] {
        assert!(matches!(read(text).await, Err(HttpError::Io(_))), "{text}");
    }
}

#[test]
fn a_question_is_one_post() {
    let place = Place {
        port: 81,
        path: "/a?b=1".to_owned(),
    };
    let bytes = request("2001:db8::1", &place, "urn:x", Some("Digest y"), "\u{e4}");
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.starts_with("POST /a?b=1 HTTP/1.1\r\nHost: [2001:db8::1]:81\r\n"));
    assert!(text.contains("action=\"urn:x\"\r\n"));
    assert!(text.contains("Content-Length: 2\r\nAuthorization: Digest y\r\n"));
    assert!(text.ends_with("\r\n\r\n\u{e4}"));
}
