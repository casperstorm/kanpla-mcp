//! The MCP tools, one file per group.
//!
//! To add a tool, write a `#[tool]` method in one of these files. To add a
//! group, create a file with its own `#[tool_router(router = ..)]` block and
//! add that router to [`router`] below.
//!
//! Tools return `Result<Json<T>, String>`: `T` becomes structured output with
//! a published schema, and the `String` becomes a tool error the model can
//! read and act on.

mod menu;
mod modules;

use rmcp::handler::server::router::tool::ToolRouter;

use crate::server::KanplaServer;

pub fn router() -> ToolRouter<KanplaServer> {
    KanplaServer::modules_router() + KanplaServer::menu_router()
}
