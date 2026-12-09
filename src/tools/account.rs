use rmcp::{Json, tool, tool_router};

use crate::account::Account;
use crate::server::KanplaServer;

#[tool_router(router = account_router, vis = "pub(super)")]
impl KanplaServer {
    #[tool(
        description = "Returns the Kanpla account's balance per currency, and the people the \
                       account can order for, each with display name, group (such as a class) \
                       and site (such as a school). Read-only: money cannot be added or spent.",
        annotations(title = "Get account", read_only_hint = true)
    )]
    async fn get_account(&self) -> Result<Json<Account>, String> {
        self.client()?
            .account()
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }
}
