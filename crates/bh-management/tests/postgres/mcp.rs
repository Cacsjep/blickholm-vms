//! A program with an access key: it reads at once, and what it wants to change waits for a person.

use bh_management::session::Limits;
use bh_model::server::Server;
use serde_json::{Value, json};

use super::devices::{done, failed};
use super::testing::{Browser, Running};
use super::{Peer, page, request, result, show, with_database};

/// Makes a key for the first user and gives back its id and a program that has it.
pub(super) async fn program(
    running: &Running,
    browser: &mut Browser,
    name: &str,
) -> (Value, Browser) {
    let body = json!({ "with": { "name": name, "days": 30 } });
    let made = result(browser, "key.add", body).await;
    assert_eq!(made["state"], "done", "{made}");
    let mut program = Browser::new(running);
    program.key = Some(made["value"]["secret"].as_str().unwrap().to_owned());
    (made["value"]["key"]["id"].clone(), program)
}

async fn ask(program: &mut Browser, method: &str, params: Value) -> Value {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let answer = program.call("POST", "/mcp", Some(&body)).await;
    assert_eq!(answer.status, 200);
    let mut answer: Value = answer.json();
    assert!(answer.get("error").is_none(), "{answer}");
    answer["result"].take()
}

/// Calls a tool and gives back the data between the marks.
async fn tool(program: &mut Browser, name: &str, arguments: Value) -> Value {
    let params = json!({ "name": name, "arguments": arguments });
    let result = ask(program, "tools/call", params).await;
    let text = result["content"][0]["text"].as_str().unwrap();
    let mark = text.lines().last().unwrap();
    let data = text.split(&format!("\n{mark}")).nth(1).unwrap();
    serde_json::from_str(data.trim()).unwrap()
}

/// Asks to accept the server and gives back the id of the plan.
pub(super) async fn wish(program: &mut Browser, server: &Server) -> Value {
    let arguments = json!({ "targets": { "ids": [server.id] } });
    let answer = tool(program, "server_accept", arguments).await;
    assert_eq!(answer["results"][0]["after"]["state"], "accepted");
    assert!(answer["plan"].is_string(), "{answer}");
    answer["plan"].clone()
}

async fn plan(browser: &mut Browser, id: &Value) -> Value {
    done(browser, "plan.show", id, json!({})).await["thing"].take()
}

async fn state(browser: &mut Browser) -> Value {
    json!(show(browser).await.servers[0].state)
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn what_a_program_wants_is_done_when_a_person_confirms_it() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let (_, mut program) = program(&running, &mut browser, "Reports").await;

        let version = json!({ "protocolVersion": "2025-11-25", "capabilities": {} });
        let welcome = ask(&mut program, "initialize", version).await;
        assert_eq!(welcome["protocolVersion"], "2025-11-25");
        let listed = ask(&mut program, "tools/list", json!({})).await;
        let tools = listed["tools"].as_array().unwrap();
        let has = |name: &str| tools.iter().any(|tool| tool["name"] == name);
        assert!(has("system_show") && has("server_accept") && has("plan_show"));
        assert!(!has("plan_confirm") && !has("plan_refuse") && !has("key_add"));

        let system = tool(&mut program, "system_show", json!({})).await;
        let servers = &system["results"][0]["value"]["servers"];
        assert_eq!(servers[0]["state"], "pending");
        let id = wish(&mut program, &server).await;
        assert_eq!(state(&mut browser).await, "pending", "nothing was changed");

        let found = plan(&mut browser, &id).await;
        assert_eq!(found["state"], "waiting");
        assert_eq!(found["action"], "server.accept");
        assert_eq!(
            (&found["key"], &found["count"]),
            (&json!("Reports"), &json!(1))
        );
        assert_eq!(found["shown"][0]["before"]["state"], "pending");

        let seen = json!({ "version": 2 });
        let code = failed(&mut browser, "plan.confirm", &id, seen).await;
        assert_eq!(code, "plan.changed");
        let seen = json!({ "version": found["version"] });
        let ended = done(&mut browser, "plan.confirm", &id, seen.clone()).await;
        assert_eq!(ended["thing"]["state"], "confirmed");
        assert_eq!(ended["thing"]["results"][0]["state"], "done");
        assert_eq!(state(&mut browser).await, "accepted");
        let code = failed(&mut browser, "plan.confirm", &id, seen).await;
        assert_eq!(code, "plan.ended", "it runs once");

        let arguments = json!({ "targets": { "ids": [id] } });
        let told = tool(&mut program, "plan_show", arguments).await;
        assert_eq!(told["results"][0]["thing"]["state"], "confirmed");
        assert_eq!(told["results"][0]["thing"]["ended_by"], "admin");
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn a_plan_that_would_do_something_else_by_now_is_shown_again() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let (_, mut program) = program(&running, &mut browser, "Reports").await;
        let id = wish(&mut program, &server).await;
        // The server comes back with another version, which the plan has not shown.
        peer.ask(&request("rec-01.vms.example", "0.2.0")).await;

        let seen = json!({ "version": 1 });
        let code = failed(&mut browser, "plan.confirm", &id, seen).await;
        assert_eq!(code, "plan.changed");
        assert_eq!(state(&mut browser).await, "pending");
        let found = plan(&mut browser, &id).await;
        assert_eq!(
            (&found["version"], &found["state"]),
            (&json!(2), &json!("waiting"))
        );
        assert_eq!(found["shown"][0]["after"]["version"], "0.2.0");
        done(&mut browser, "plan.confirm", &id, json!({ "version": 2 })).await;
        assert_eq!(state(&mut browser).await, "accepted");
        running.end().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs Postgres: cargo xtask test-db"]
async fn without_a_key_that_is_valid_nobody_gets_in() {
    with_database(|settings| async move {
        let running = page::start(settings, Limits::default()).await;
        let mut browser = page::set_up(&running).await;
        let peer = Peer::new(&running);
        let server = peer.ask(&request("rec-01.vms.example", "0.1.0")).await;
        let (key, mut program) = program(&running, &mut browser, "Reports").await;
        let taken = json!({ "with": { "name": "REPORTS", "days": 1 } });
        let answer = result(&mut browser, "key.add", taken).await;
        assert_eq!(answer["error"]["code"], "key.name_taken");
        let keys = result(&mut browser, "key.list", json!({})).await;
        assert_eq!(keys["things"][0]["id"], key);
        let secret = program.key.clone().unwrap();
        assert!(!keys.to_string().contains(&secret));

        let refused = wish(&mut program, &server).await;
        done(&mut browser, "plan.refuse", &refused, json!({})).await;
        let left = wish(&mut program, &server).await;
        done(&mut browser, "key.end", &key, json!({})).await;
        for id in [&refused, &left] {
            let found = plan(&mut browser, id).await;
            assert_eq!(found["state"], "refused");
        }
        assert_eq!(state(&mut browser).await, "pending");

        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        for key in [Some(secret), Some("x".to_owned()), None] {
            program.key = key;
            let answer = program.call("POST", "/mcp", Some(&ping)).await;
            assert_eq!(answer.refusal(), (401, "key.needed".to_owned()));
            assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
        }
        // The cookie of a person opens nothing here.
        let answer = browser.call("POST", "/mcp", Some(&ping)).await;
        assert_eq!(answer.refusal(), (401, "key.needed".to_owned()));
        running.end().await;
    })
    .await;
}
