//! Programs that use the product over MCP. `bh-mcp` does the work; here it gets the database, the
//! key that seals, and the actions of this service.

use bh_action::{Answer, Caller, Later};
use bh_auth::SealKey;
use bh_devices::Config;
use bh_mcp::{House, Plans};
use bh_model::action::{Action, Call};
use bh_model::error::ApiError;
use bh_node::{Node, Service};

use crate::KEY_FILE;
use crate::actions::Actions;

pub(crate) fn plans(node: &Node, config: &Config) -> Plans {
    let key = SealKey::load_or_create(&node.places().data_folder.join(KEY_FILE));
    let config = config.clone();
    Plans::new(move || config.db(), key)
}

pub(crate) fn add(config: &Config, actions: Actions, service: &mut Service) {
    let config = config.clone();
    bh_mcp::add_route(service.routes(), move || config.db(), actions);
}

impl House for Actions {
    fn offered<'a>(&'a self, caller: &'a Caller) -> Later<'a, Result<Vec<Action>, ApiError>> {
        Box::pin(async move {
            let found = Actions::offered(self, caller).await?;
            Ok(found.into_iter().copied().collect())
        })
    }

    fn run(
        &self,
        caller: Caller,
        name: String,
        call: Call,
    ) -> Later<'static, Result<Answer, ApiError>> {
        let this = self.clone();
        Box::pin(async move {
            let host = this.host();
            let ended = Actions::run(this, host, caller, name, call).await;
            ended.map_err(|(_, why)| why)
        })
    }
}
