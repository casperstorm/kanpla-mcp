use std::time::SystemTime;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{Json, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::date::Date;
use crate::orders::Order;
use crate::server::KanplaServer;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetOrdersArgs {
    #[schemars(description = "First day, as YYYY-MM-DD. Defaults to today in Danish time.")]
    date: Option<Date>,
    #[schemars(
        description = "Last day, inclusive, as YYYY-MM-DD, for a range of at most 31 \
                              days. Defaults to `date`."
    )]
    until: Option<Date>,
}

#[derive(Serialize, JsonSchema)]
pub struct OrderList {
    orders: Vec<Order>,
}

#[tool_router(router = orders_router, vis = "pub(super)")]
impl KanplaServer {
    #[tool(
        description = "Returns what is ordered on the Kanpla account for one day or a range of \
                       days: one entry per day, module and person, with the person's display \
                       name and the ordered items, quantities and chosen options. A day with no \
                       entry has no order. Read-only: orders cannot be placed or changed.",
        annotations(title = "Get orders", read_only_hint = true)
    )]
    async fn get_orders(
        &self,
        Parameters(args): Parameters<GetOrdersArgs>,
    ) -> Result<Json<OrderList>, String> {
        let today = Date::today_in_copenhagen(SystemTime::now());
        let range = super::date_range(args.date, args.until, today)?;
        let orders = self
            .client()?
            .orders(range)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Json(OrderList { orders }))
    }
}
