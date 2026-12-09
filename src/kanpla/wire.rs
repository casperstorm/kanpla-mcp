//! Serde types for the `load/frontend` and `load/orderHistory` responses.
//!
//! The endpoints are internal and undocumented, so parsing is forgiving: only
//! the outermost shape (an object whose `offers` is an object, or whose
//! `orders` is an array) is required.
//! Everything below is wrapped in [`Lenient`], so one unexpected value costs
//! us that field, item or module, not the whole response.
//!
//! ```text
//! offers[moduleId].items[]
//!   .name, .category, .description, .allergens, .nutrition
//!   .dates[<unix seconds>]            keyed by the day's UTC midnight
//!     .available
//!     .menu { name, description, allergens { code: bool }, nutrition }
//! allModules[] { id, name, type, flow }   every module of the site
//! modules[]    { id | moduleId, name }    the modules the app shows the user
//! user   { balances { currency: hundredths } }
//! child  { displayName, groupName, school_name, schoolId, partnerId }
//!                                          the person the app has selected
//! children[]                               everyone on the account, same shape
//! school { id, partnerId }
//! ```
//!
//! and, from `load/orderHistory`:
//!
//! ```text
//! orders[] { dateSeconds, moduleId, displayName, deleted, isRefunded }
//!   .orderLines[] { name, category, amount, options { key: { name, amount } } }
//! ```
//!
//! An item is one of two things, and nothing in the payload says which:
//!
//! - a *menu slot* such as "Lunch", whose `dates` carry the dish planned for
//!   each day in `menu`, and whose own `name` is the category;
//! - a *product* such as a sandwich, sold as itself on every day it is
//!   available, whose `dates` never carry a `menu`.
//!
//! `offers` can have an entry for a module that `modules` leaves out, so names
//! are looked up in `allModules` first.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// A value that deserialises to `None` instead of failing when it is missing,
/// `null`, or of an unexpected type.
#[derive(Debug)]
pub struct Lenient<T>(Option<T>);

impl<T> Lenient<T> {
    pub fn get(&self) -> Option<&T> {
        self.0.as_ref()
    }
}

impl<T: Copy> Lenient<T> {
    pub fn copied(&self) -> Option<T> {
        self.0
    }
}

impl<T> Default for Lenient<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Lenient<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self(T::deserialize(value).ok()))
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frontend {
    pub offers: BTreeMap<String, Lenient<Offer>>,
    pub all_modules: Lenient<Vec<Lenient<Module>>>,
    pub modules: Lenient<Vec<Lenient<Module>>>,
    pub child: Lenient<Child>,
    pub children: Lenient<Vec<Lenient<Child>>>,
    pub school: Lenient<School>,
    pub user: Lenient<User>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct User {
    /// Hundredths of the currency unit, by ISO 4217 code.
    pub balances: Lenient<BTreeMap<String, Lenient<i64>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Child {
    pub display_name: Lenient<String>,
    pub group_name: Lenient<String>,
    // The one field Kanpla spells in snake case.
    #[serde(rename = "school_name")]
    pub school_name: Lenient<String>,
    pub school_id: Lenient<String>,
    pub partner_id: Lenient<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct School {
    pub id: Lenient<String>,
    pub partner_id: Lenient<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OrderHistory {
    pub orders: Vec<Lenient<Order>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the fields are named after Kanpla's"
)]
pub struct Order {
    /// The UTC midnight of the day the order is for.
    pub date_seconds: Lenient<i64>,
    pub module_id: Lenient<String>,
    pub display_name: Lenient<String>,
    pub deleted: Lenient<bool>,
    pub is_refunded: Lenient<bool>,
    pub order_lines: Lenient<Vec<Lenient<OrderLine>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OrderLine {
    pub name: Lenient<String>,
    pub category: Lenient<String>,
    pub amount: Lenient<f64>,
    pub options: Lenient<BTreeMap<String, Lenient<OrderOption>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OrderOption {
    pub name: Lenient<String>,
    pub amount: Lenient<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub items: Vec<Lenient<Item>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the fields mirror the names Kanpla uses"
)]
pub struct Module {
    pub id: Lenient<String>,
    pub module_id: Lenient<String>,
    pub name: Lenient<String>,
    #[serde(rename = "type")]
    pub kind: Lenient<String>,
    pub flow: Lenient<String>,
}

/// A menu slot or a product; see the module documentation.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Item {
    pub name: Lenient<String>,
    pub category: Lenient<String>,
    pub description: Lenient<String>,
    pub allergens: Lenient<Allergens>,
    pub nutrition: Lenient<Nutrition>,
    pub dates: Lenient<BTreeMap<String, Lenient<DateEntry>>>,
}

/// Allergen code → present. Codes containing `:` are sub-classifications.
pub type Allergens = BTreeMap<String, Lenient<bool>>;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DateEntry {
    pub available: Lenient<bool>,
    pub menu: Lenient<Menu>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Menu {
    pub name: Lenient<String>,
    pub description: Lenient<String>,
    pub allergens: Lenient<Allergens>,
    pub nutrition: Lenient<Nutrition>,
}

/// Nutrient amounts per `serving_basis`; energy is in kcal, the rest in grams.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Nutrition {
    /// Portion size in grams.
    pub serving_size: Lenient<f64>,
    pub serving_basis: Lenient<String>,
    pub energy: Lenient<f64>,
    pub protein: Lenient<f64>,
    pub fat: Lenient<f64>,
    pub fat_saturated: Lenient<f64>,
    pub carbohydrates: Lenient<f64>,
    pub sugar: Lenient<f64>,
    pub fibre: Lenient<f64>,
    pub salt: Lenient<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_type_mismatches_become_none() {
        let menu: Menu = serde_json::from_str(
            r#"{ "name": 42, "description": null, "allergens": { "milk": "yes", "egg": true } }"#,
        )
        .unwrap();
        assert!(menu.name.get().is_none());
        assert!(menu.description.get().is_none());
        let allergens = menu.allergens.get().unwrap();
        assert_eq!(allergens["milk"].copied(), None);
        assert_eq!(allergens["egg"].copied(), Some(true));
    }

    #[test]
    fn a_broken_item_does_not_spoil_its_neighbours() {
        let offer: Offer =
            serde_json::from_str(r#"{ "items": ["garbage", { "name": "Soup" }] }"#).unwrap();
        assert!(offer.items[0].get().is_none());
        let soup = offer.items[1].get().unwrap();
        assert_eq!(soup.name.get().map(String::as_str), Some("Soup"));
    }

    #[test]
    fn a_broken_offer_does_not_spoil_other_modules() {
        let frontend: Frontend = serde_json::from_str(
            r#"{ "offers": { "a": null, "b": { "items": {} }, "c": { "items": [] } } }"#,
        )
        .unwrap();
        assert_eq!(frontend.offers.len(), 3);
        assert!(frontend.offers["a"].get().is_none());
        assert!(frontend.offers["b"].get().is_none());
        assert!(frontend.offers["c"].get().is_some());
    }

    #[test]
    fn a_broken_skeleton_is_an_error() {
        assert!(serde_json::from_str::<Frontend>(r#"{ "offers": [] }"#).is_err());
        assert!(
            serde_json::from_str::<Frontend>("{}")
                .unwrap()
                .offers
                .is_empty()
        );
    }
}
