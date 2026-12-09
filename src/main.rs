//! An unofficial, read-only Model Context Protocol server for Kanpla.
//!
//! The layers, each depending only on those below it:
//!
//! - [`tools`]: one file per group of MCP tools.
//! - [`server`]: the MCP server the tools are registered on.
//! - [`kanpla`]: authentication and the Kanpla HTTP client.
//! - [`menu`], [`orders`], [`account`], [`date`]: pure mapping from Kanpla's
//!   payloads to menus, orders and the account summary.
//! - [`config`], [`secret`], [`error`]: shared foundations.

mod account;
mod config;
mod date;
mod error;
mod kanpla;
mod menu;
mod orders;
mod secret;
mod server;
mod tools;

use std::process::ExitCode;

use rmcp::ServiceExt;
use rmcp::transport::stdio;

use crate::server::KanplaServer;

// Standard output carries the MCP protocol, so diagnostics go to standard
// error only.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kanpla-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let service = KanplaServer::from_env().serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
