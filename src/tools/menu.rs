use std::time::SystemTime;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{Json, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::date::{Date, DateRange, DateRangeError};
use crate::kanpla::ModuleMenu;
use crate::server::KanplaServer;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetMenuArgs {
    #[schemars(description = "First day, as YYYY-MM-DD. Defaults to today in Danish time.")]
    date: Option<Date>,
    #[schemars(
        description = "Last day, inclusive, as YYYY-MM-DD, for a multi-day menu of at \
                              most 31 days. Defaults to `date`."
    )]
    until: Option<Date>,
    #[schemars(
        description = "Module to read. Defaults to KANPLA_MODULE_ID, then to the \
                              account's only module or its only menu-preview module. Use \
                              `list_modules` to find ids."
    )]
    module_id: Option<String>,
}

impl GetMenuArgs {
    fn range(&self, today: Date) -> Result<DateRange, String> {
        let first = self.date.unwrap_or(today);
        let Some(last) = self.until else {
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
}

#[tool_router(router = menu_router, vis = "pub(super)")]
impl KanplaServer {
    #[tool(
        description = "Returns the menu of one module for one day or a range of days: each day's \
                       dishes with category, description, allergens, portion size and nutrition \
                       per 100 g and per portion, as far as the canteen published them. A shop \
                       module lists every product on sale each day, so ask for few days at a \
                       time. A day with no dishes means the canteen is closed or has not \
                       published a menu.",
        annotations(title = "Get menu", read_only_hint = true)
    )]
    async fn get_menu(
        &self,
        Parameters(args): Parameters<GetMenuArgs>,
    ) -> Result<Json<ModuleMenu>, String> {
        let range = args.range(Date::today_in_copenhagen(SystemTime::now()))?;
        self.client()?
            .menu(args.module_id.as_deref(), range)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(date: Option<&str>, until: Option<&str>) -> GetMenuArgs {
        GetMenuArgs {
            date: date.map(|date| date.parse().unwrap()),
            until: until.map(|until| until.parse().unwrap()),
            module_id: None,
        }
    }

    fn days(args: &GetMenuArgs) -> Vec<String> {
        let today = "2026-12-09".parse().unwrap();
        let range = args.range(today).unwrap();
        range.days().map(|day| day.to_string()).collect()
    }

    #[test]
    fn defaults_to_today() {
        assert_eq!(days(&args(None, None)), ["2026-12-09"]);
        assert_eq!(days(&args(Some("2026-12-11"), None)), ["2026-12-11"]);
    }

    #[test]
    fn until_extends_from_today_or_from_date() {
        assert_eq!(
            days(&args(None, Some("2026-12-11"))),
            ["2026-12-09", "2026-12-10", "2026-12-11"]
        );
        assert_eq!(
            days(&args(Some("2026-12-14"), Some("2026-12-15"))),
            ["2026-12-14", "2026-12-15"]
        );
    }

    #[test]
    fn explains_bad_ranges() {
        let today = "2026-12-09".parse().unwrap();
        let backwards = args(Some("2026-12-14"), Some("2026-12-10"));
        assert_eq!(
            backwards.range(today).unwrap_err(),
            "until (2026-12-10) is before date (2026-12-14)"
        );
        let endless = args(None, Some("2027-12-09"));
        assert!(
            endless
                .range(today)
                .unwrap_err()
                .contains("longer than 31 days")
        );
    }
}
