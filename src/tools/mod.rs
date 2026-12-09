//! The MCP tools, one file per group.
//!
//! To add a tool, write a `#[tool]` method in one of these files. To add a
//! group, create a file with its own `#[tool_router(router = ..)]` block and
//! add that router to [`router`] below.
//!
//! Tools return `Result<Json<T>, String>`: `T` becomes structured output with
//! a published schema, and the `String` becomes a tool error the model can
//! read and act on.

mod account;
mod menu;
mod modules;
mod orders;

use rmcp::handler::server::router::tool::ToolRouter;

use crate::date::{Date, DateRange, DateRangeError};
use crate::server::KanplaServer;

pub fn router() -> ToolRouter<KanplaServer> {
    KanplaServer::modules_router()
        + KanplaServer::menu_router()
        + KanplaServer::orders_router()
        + KanplaServer::account_router()
}

/// The range a tool's `date` and `until` arguments describe: one day, by
/// default today, unless `until` extends it.
fn date_range(date: Option<Date>, until: Option<Date>, today: Date) -> Result<DateRange, String> {
    let first = date.unwrap_or(today);
    let Some(last) = until else {
        return Ok(DateRange::single(first));
    };
    DateRange::new(first, last).map_err(|error| match error {
        DateRangeError::EndsBeforeStart => format!("until ({last}) is before date ({first})"),
        DateRangeError::TooLong => format!(
            "the range {first} to {last} is longer than {} days",
            DateRange::MAX_DAYS
        ),
    })
}
