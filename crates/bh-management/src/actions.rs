//! The two routes through which a person uses every function of the product: one says what they
//! may do, the other does it. The actions themselves stand in the modules of their features;
//! what is checked before one runs is the work of `bh-action`.

mod host;

use std::sync::Arc;

use bh_action::{Answer, Caller, Catalogue, Host, Refusal, Way};
use bh_http::{Access, Method, Request, Response};
use bh_model::action::{Action, Call};
use bh_node::{Node, Service};
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::database::Database;
use crate::session;
use crate::with;
use host::Installation;

/// So many requests may be at work at the same time. One goes on when its caller has left, so
/// nothing else limits them.
const AT_ONCE: u32 = 64;

/// Clones are the same one.
#[derive(Clone)]
struct Actions {
    catalogue: Arc<Catalogue>,
    database: Database,
    running: Arc<Semaphore>,
}

/// The answer of `GET /api/actions`.
#[derive(Serialize)]
struct Offered<'a> {
    actions: Vec<&'a Action>,
}

pub fn add(node: &Node, database: &Database, catalogue: Catalogue, service: &mut Service) {
    let this = Actions {
        catalogue: Arc::new(catalogue),
        database: database.clone(),
        running: Arc::new(Semaphore::new(AT_ONCE as usize)),
    };
    let (stop, running) = (node.stop().clone(), Arc::clone(&this.running));
    // The service does not end before what has begun has ended, with its audit entries.
    service.work("actions", async move {
        stop.wait().await;
        let _all = running.acquire_many(AT_ONCE).await;
        running.close();
    });
    service
        .routes()
        .route(
            Method::Get,
            "/api/actions",
            Access::User,
            "Lists what the user may do at one place at least, with the inputs of each action.",
            with(&this, list),
        )
        .route(
            Method::Post,
            "/api/do/{name}",
            Access::User,
            "Runs an action on its targets, or with \"try\" says what it would change.",
            with(&this, post),
        );
}

async fn list(this: Actions, request: Request) -> Result<Response, Response> {
    let caller = caller(&request)?;
    let held = this.host(&request).held(&caller).await;
    let held = held.map_err(|why| refused(Refusal::Service(why)))?;
    Ok(Response::json(&Offered {
        actions: this.catalogue.list(&caller, &held),
    }))
}

async fn post(this: Actions, request: Request) -> Result<Response, Response> {
    let caller = caller(&request)?;
    let name = request.value("name").unwrap_or_default().to_owned();
    let call: Call = request.json()?;
    let host = this.host(&request);
    let answer = this.run(host, caller, name, call).await?;
    Ok(Response::json(&answer))
}

fn caller(request: &Request) -> Result<Caller, Response> {
    Ok(Caller {
        user: session::user(request)?.clone(),
        way: Way::Page,
    })
}

impl Actions {
    fn host(&self, request: &Request) -> Installation {
        let from = session::place(session::address(request.caller()));
        Installation::new(&self.database, from)
    }

    /// Runs the action to its end, also when the request is given up meanwhile.
    async fn run(
        self,
        host: impl Host + 'static,
        caller: Caller,
        name: String,
        call: Call,
    ) -> Result<Answer, Response> {
        let turn = self.running.try_acquire_owned().map_err(|_| busy())?;
        let catalogue = self.catalogue;
        let work = tokio::spawn(async move {
            let _turn = turn;
            let trial = call.try_first;
            catalogue.run(&host, caller, &name, call, trial).await
        });
        match work.await {
            Ok(ended) => ended.map_err(refused),
            Err(lost) => {
                bh_log::error!("An action was not finished: {lost}");
                Err(broken())
            }
        }
    }
}

fn refused(refusal: Refusal) -> Response {
    let status = match refusal {
        Refusal::NotFound(_) => 404,
        Refusal::Invalid(_) => 400,
        Refusal::NeedsConsent(_) => 403,
        Refusal::Service(_) => 503,
    };
    Response::from_error(status, refusal.into_error())
}

fn busy() -> Response {
    Response::error(
        503,
        "action.busy",
        format!(
            "Nothing was done, because the management server is stopping or works on {AT_ONCE} \
             other requests already: try again in a moment."
        ),
    )
    .with_value("most", AT_ONCE.to_string())
}

fn broken() -> Response {
    Response::error(
        500,
        "action.broken",
        "The action stopped halfway because of a mistake in the program, so some of it may be \
         done: load the page again to see how things are now, and report it to Blickholm with \
         the log of the management server.",
    )
}

#[cfg(test)]
mod tests;
