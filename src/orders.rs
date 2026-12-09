//! Turns the raw order history into the orders placed for each day. Pure, no
//! I/O.

use schemars::JsonSchema;
use serde::Serialize;

use crate::date::{Date, DateRange, Weekday};
use crate::kanpla::{Module, wire};

/// What one person has ordered from one module for one day.
#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Order {
    pub date: Date,
    pub weekday: Weekday,
    pub module: Module,
    /// The display name of the person the order is for, as Kanpla shows it.
    pub ordered_for: String,
    /// Kanpla's own refund flag, passed through unchanged.
    pub refunded: bool,
    pub lines: Vec<OrderLine>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct OrderLine {
    pub name: String,
    pub category: String,
    pub quantity: f64,
    /// Extras chosen for this line, such as a spread or a dressing.
    pub options: Vec<OrderOption>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct OrderOption {
    pub name: String,
    pub quantity: f64,
}

/// The module ids the web app asks orders for, built the way the app builds
/// them from the modules it shows the user:
///
/// - home screens and menu previews take no orders and are left out;
/// - a `flex` module keeps the user's own orders under `<id>-individual`;
/// - every other module is asked for by its plain id.
///
/// The app also checks whether the user is eligible to order from a `flex`
/// module before asking. That check is not repeated here: asking about a
/// module with no orders is harmless.
pub fn requested_module_ids(frontend: &wire::Frontend) -> Vec<String> {
    let label = |label: &wire::Lenient<String>, expected: &str| {
        label.get().is_some_and(|label| label == expected)
    };
    frontend
        .modules
        .get()
        .into_iter()
        .flatten()
        .filter_map(wire::Lenient::get)
        .filter(|module| !label(&module.kind, "homescreen") && !label(&module.flow, "menuPreview"))
        .filter_map(|module| {
            let id = module.id.get().or(module.module_id.get())?;
            Some(if label(&module.kind, "flex") {
                format!("{id}-individual")
            } else {
                id.clone()
            })
        })
        .collect()
}

/// The orders in `range` that are not deleted and have at least one line,
/// oldest first. `describe` supplies the module an order belongs to.
///
/// Kanpla creates an order with no lines for each day of a subscription on
/// which nothing was chosen; those say nothing and are dropped.
pub fn orders(
    history: &wire::OrderHistory,
    range: DateRange,
    describe: impl Fn(&str) -> Module,
) -> Vec<Order> {
    let mut orders: Vec<Order> = history
        .orders
        .iter()
        .filter_map(wire::Lenient::get)
        .filter_map(|order| {
            if order.deleted.copied() == Some(true) {
                return None;
            }
            let date = Date::from_unix_seconds(order.date_seconds.copied()?);
            let lines: Vec<OrderLine> = order
                .order_lines
                .get()?
                .iter()
                .filter_map(wire::Lenient::get)
                .filter_map(line)
                .collect();
            if lines.is_empty() || !range.contains(date) {
                return None;
            }
            Some(Order {
                date,
                weekday: date.weekday(),
                module: describe(order.module_id.get()?),
                ordered_for: order.display_name.get().cloned().unwrap_or_default(),
                refunded: order.is_refunded.copied() == Some(true),
                lines,
            })
        })
        .collect();
    orders.sort_by(|a, b| {
        (a.date, &a.module.module_id, &a.ordered_for).cmp(&(
            b.date,
            &b.module.module_id,
            &b.ordered_for,
        ))
    });
    orders
}

fn line(line: &wire::OrderLine) -> Option<OrderLine> {
    let name = line.name.get().filter(|name| !name.is_empty())?;
    let options = line
        .options
        .get()
        .into_iter()
        .flat_map(|options| options.values())
        .filter_map(wire::Lenient::get)
        .filter_map(|option| {
            Some(OrderOption {
                name: option.name.get().filter(|name| !name.is_empty())?.clone(),
                quantity: option.amount.copied().unwrap_or(1.0),
            })
        })
        .collect();
    Some(OrderLine {
        name: name.clone(),
        category: line.category.get().cloned().unwrap_or_default(),
        quantity: line.amount.copied().unwrap_or(1.0),
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frontend() -> wire::Frontend {
        serde_json::from_str(include_str!("../tests/fixtures/frontend.json")).unwrap()
    }

    fn history() -> wire::OrderHistory {
        serde_json::from_str(include_str!("../tests/fixtures/order_history.json")).unwrap()
    }

    fn module(module_id: &str) -> Module {
        Module {
            module_id: module_id.to_owned(),
            name: module_id.to_uppercase(),
            kind: None,
            flow: None,
        }
    }

    fn orders_between(first: &str, last: &str) -> Vec<Order> {
        let range = DateRange::new(first.parse().unwrap(), last.parse().unwrap()).unwrap();
        orders(&history(), range, module)
    }

    #[test]
    fn asks_for_the_modules_the_app_asks_for() {
        assert_eq!(
            requested_module_ids(&frontend()),
            // Not the menu preview or the home screen; `flex` gets a suffix.
            ["mod-cafe", "mod-milk-individual", "mod-till"]
        );
    }

    #[test]
    fn keeps_only_orders_that_say_something() {
        let orders = orders_between("2026-10-16", "2026-10-20");
        let summary: Vec<(String, &str, usize)> = orders
            .iter()
            .map(|order| {
                (
                    order.date.to_string(),
                    order.module.module_id.as_str(),
                    order.lines.len(),
                )
            })
            .collect();
        // Dropped: one with no lines, one deleted, one outside the range, and
        // one that is not an order at all. The rest are sorted by day.
        assert_eq!(
            summary,
            [
                ("2026-10-16".to_owned(), "mod-shop", 2),
                ("2026-10-19".to_owned(), "mod-milk", 1),
            ]
        );
    }

    #[test]
    fn maps_lines_and_options() {
        let orders = orders_between("2026-10-16", "2026-10-16");
        let order = &orders[0];
        assert_eq!(order.weekday, Weekday::Friday);
        assert_eq!(order.ordered_for, "Sam T.");
        assert!(order.refunded);
        assert_eq!(order.module.name, "MOD-SHOP");

        let bun = &order.lines[0];
        assert_eq!((bun.name.as_str(), bun.quantity), ("Bun", 2.0));
        assert_eq!(bun.category, "Snacks");
        let options: Vec<&str> = bun.options.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(options, ["Butter", "Cheese"]);
        assert!(order.lines[1].options.is_empty());
    }

    #[test]
    fn serialises_without_identifiers_or_prices() {
        let orders = orders_between("2026-10-16", "2026-10-16");
        let json = serde_json::to_string(&orders).unwrap();
        for hidden in ["child", "user", "Price", "price", "Samantha"] {
            assert!(!json.contains(hidden), "{hidden} in {json}");
        }
    }
}
