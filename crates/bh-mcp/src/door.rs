//! The one address for programs. Who shows a key that is known gets in, with the rights of the
//! user of that key.

use std::sync::Arc;

use bh_action::{Answer, Caller, Later, Way};
use bh_db::Db;
use bh_http::{Access, Caller as Sender, Method, Request, Response, Router};
use bh_model::action::{Action, Call};
use bh_model::error::ApiError;
use serde_json::{Value as Json, json};

use crate::keys::hash_of;
use crate::protocol::{self, Ask, BAD_PARAMS, Headers, Message, Reply};
use crate::{Database, query_error, said, tools};

pub const PATH: &str = "/mcp";

/// The actions of the service this runs in.
pub trait House: Send + Sync {
    /// What the caller may do, or ask for, at one place at least.
    fn offered<'a>(&'a self, caller: &'a Caller) -> Later<'a, Result<Vec<Action>, ApiError>>;

    /// Runs an action to its end, also when nobody waits for the answer any more.
    fn run(
        &self,
        caller: Caller,
        name: String,
        call: Call,
    ) -> Later<'static, Result<Answer, ApiError>>;
}

#[derive(Clone)]
struct Door {
    database: Database,
    house: Arc<dyn House>,
}

pub fn add_route(
    router: &mut Router,
    database: impl Fn() -> Result<Db, ApiError> + Send + Sync + 'static,
    house: impl House + 'static,
) {
    let this = Door {
        database: Arc::new(database),
        house: Arc::new(house),
    };
    router.route(
        Method::Post,
        PATH,
        Access::Open,
        "Answers programs that speak MCP and show an access key.",
        move |request: Request| post(this.clone(), request),
    );
}

async fn post(this: Door, request: Request) -> Result<Response, Response> {
    request.check_page()?;
    let caller = this.caller(&request).await?;
    let headers = Headers {
        version: request.header("mcp-protocol-version"),
        method: request.header("mcp-method"),
        name: request.header("mcp-name"),
    };
    let reply = match protocol::read(&headers, request.body()) {
        Ok(Message::Notice) => return Ok(Response::accepted()),
        Ok(Message::Request(message)) => this.answer(&caller, message).await,
        Err(refusal) => refusal,
    };
    Ok(Response::json(&reply.body).with_status(reply.status))
}

impl Door {
    /// The user of the key, or the refusal.
    async fn caller(&self, request: &Request) -> Result<Caller, Response> {
        let shown = request.header("authorization").and_then(bearer);
        let hash = shown.and_then(hash_of).ok_or_else(no_key)?;
        let db = (self.database)().map_err(|why| Response::from_error(503, why))?;
        let key = db.use_access_key(&hash).await;
        let key = key.map_err(|why| Response::from_error(503, query_error(&why)))?;
        let key = key.ok_or_else(no_key)?;
        Ok(Caller {
            user: key.user,
            way: Way::Mcp {
                id: key.id,
                key: key.name.as_str().to_owned(),
            },
            from: match request.caller() {
                Sender::Network { addr, .. } => addr.ip().to_canonical().to_string(),
                Sender::Local { .. } => "this computer".to_owned(),
            },
        })
    }

    async fn answer(&self, caller: &Caller, mut message: protocol::Request) -> Reply {
        let (name, arguments) = match &mut message.ask {
            Ask::Initialize(version) => {
                let welcome = protocol::welcome(version, said::INSTRUCTIONS);
                return message.answer(welcome);
            }
            Ask::Discover => {
                return message.answer(protocol::discovered(said::INSTRUCTIONS));
            }
            Ask::Ping => return message.answer(json!({})),
            Ask::List(after) => {
                let after = after.take();
                return match self.house.offered(caller).await {
                    Ok(actions) => message.answer(tools::list(&actions, after.as_deref())),
                    Err(why) => message.failed(&why.error),
                };
            }
            Ask::Call { name, arguments } => (std::mem::take(name), arguments.take()),
        };
        match self.call(caller, &name, arguments).await {
            Ok(Some(result)) => message.answer(result),
            Ok(None) => {
                let shown: String = name.chars().take(100).collect();
                message.error(BAD_PARAMS, &format!("Unknown tool: {shown}"))
            }
            Err(why) => message.failed(&why.error),
        }
    }

    /// Nothing when there is no such tool for this caller.
    async fn call(
        &self,
        caller: &Caller,
        name: &str,
        arguments: Json,
    ) -> Result<Option<Json>, ApiError> {
        let actions = self.house.offered(caller).await?;
        let Some(action) = actions.iter().find(|one| tools::name_of(one) == name) else {
            return Ok(None);
        };
        let ended = match serde_json::from_value::<Call>(arguments) {
            Ok(call) => {
                let running = self.house.run(caller.clone(), action.name.to_owned(), call);
                running.await
            }
            Err(why) => Err(said::bad_arguments(&why.to_string())),
        };
        let mark = bh_auth::new_token().map_err(|why| why.api_error())?;
        let mark = format!("====={mark}=====");
        Ok(Some(said::result(action, &ended, &mark)))
    }
}

/// The key in `Bearer <key>`.
fn bearer(header: &str) -> Option<&str> {
    let (scheme, key) = header.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| key.trim())
}

/// The same for a key that is missing, wrong, over or ended, so that nobody learns which.
fn no_key() -> Response {
    Response::key_needed(ApiError::new(
        "key.needed",
        "This address is for programs with an access key, and none that is valid was shown: make \
         one in the page, and send it with each request as \"Authorization: Bearer <key>\".",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_read_from_its_header() {
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer  abc "), Some("abc"));
        for bad in ["", "abc", "Basic abc"] {
            assert_eq!(bearer(bad), None, "{bad}");
        }
    }
}
