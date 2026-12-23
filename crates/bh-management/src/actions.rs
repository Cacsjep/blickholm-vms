//! The two routes through which a person uses every function of the product: one says what they
//! may do, the other does it. The actions themselves stand in the modules of their features;
//! what is checked before one runs is the work of `bh-action`.

mod host;

use std::sync::Arc;

use bh_action::{Answer, Caller, Catalogue, Host, Refusal, Way};
use bh_devices::Config;
use bh_http::{Access, Method, Request, Response};
use bh_mcp::Plans;
use bh_model::action::{Action, Call};
use bh_model::error::ApiError;
use bh_node::{Node, Service};
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::session;
use crate::with;
use host::Installation;

/// So many requests may be at work at the same time. One goes on when its caller has left, so
/// nothing else limits them.
const AT_ONCE: u32 = 64;

/// Clones are the same one.
#[derive(Clone)]
pub(crate) struct Actions {
    catalogue: Arc<Catalogue>,
    config: Config,
    plans: Plans,
    running: Arc<Semaphore>,
}

/// The answer of `GET /api/actions`.
#[derive(Serialize)]
struct Offered<'a> {
    actions: Vec<&'a Action>,
}

pub(crate) fn add(
    node: &Node,
    config: &Config,
    catalogue: Catalogue,
    plans: Plans,
    service: &mut Service,
) {
    let this = Actions {
        catalogue: Arc::new(catalogue),
        config: config.clone(),
        plans,
        running: Arc::new(Semaphore::new(AT_ONCE as usize)),
    };
    let ours = config.clone();
    this.plans.bind(&this.catalogue, move |plans| {
        Box::new(Installation::new(&ours, plans))
    });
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
    crate::programs::add(config, this, service);
}

async fn list(this: Actions, request: Request) -> Result<Response, Response> {
    let caller = caller(&request)?;
    let actions = this.offered(&caller).await;
    let actions = actions.map_err(|why| Response::from_error(503, why))?;
    Ok(Response::json(&Offered { actions }))
}

async fn post(this: Actions, request: Request) -> Result<Response, Response> {
    let caller = caller(&request)?;
    let name = request.value("name").unwrap_or_default().to_owned();
    let call: Call = request.json()?;
    let host = this.host();
    match this.run(host, caller, name, call).await {
        Ok(answer) => Ok(Response::json(&answer)),
        Err((status, why)) => Err(Response::from_error(status, why)),
    }
}

fn caller(request: &Request) -> Result<Caller, Response> {
    Ok(Caller {
        user: session::user(request)?.clone(),
        way: Way::Page,
        from: session::place(session::address(request.caller())),
    })
}

impl Actions {
    pub(crate) fn host(&self) -> Installation {
        Installation::new(&self.config, &self.plans)
    }

    /// What the caller may do at one place at least.
    pub(crate) async fn offered(&self, caller: &Caller) -> Result<Vec<&Action>, ApiError> {
        let held = self.host().held(caller).await?;
        Ok(self.catalogue.list(caller, &held))
    }

    /// Runs the action to its end, also when the request is given up meanwhile. An error comes
    /// with its HTTP status.
    pub(crate) async fn run(
        self,
        host: impl Host + 'static,
        caller: Caller,
        name: String,
        call: Call,
    ) -> Result<Answer, (u16, ApiError)> {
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

fn refused(refusal: Refusal) -> (u16, ApiError) {
    let status = match refusal {
        Refusal::NotFound(_) => 404,
        Refusal::Invalid(_) => 400,
        Refusal::NeedsConsent(_) => 403,
        Refusal::Service(_) => 503,
    };
    (status, refusal.into_error())
}

fn busy() -> (u16, ApiError) {
    let sentence = format!(
        "Nothing was done, because the management server is stopping or works on {AT_ONCE} \
         other requests already: try again in a moment."
    );
    let why = ApiError::new("action.busy", sentence);
    (503, why.with("most", AT_ONCE.to_string()))
}

fn broken() -> (u16, ApiError) {
    let why = ApiError::new(
        "action.broken",
        "The action stopped halfway because of a mistake in the program, so some of it may be \
         done: load the page again to see how things are now, and report it to Blickholm with \
         the log of the management server.",
    );
    (500, why)
}

#[cfg(test)]
mod tests;
