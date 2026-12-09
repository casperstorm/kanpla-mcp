//! Serde types for the `load/frontend` response.
//!
//! The endpoint is internal and undocumented, so parsing is forgiving: only
//! the outermost shape (an object whose `offers` is an object) is required.
//! Everything below is wrapped in [`Lenient`], so one unexpected value costs
//! us that field, item or module, not the whole response.
//!
//! ```text
//! offers[moduleId].items[]
//!   .name, .category, .description, .allergens, .nutrition
//!   .days[<0 = Monday … 6 = Sunday>].disabled
//!   .dates[<unix seconds>]            keyed by the day's UTC midnight
//!     .available
//!     .menu { name, description, allergens { code: bool }, nutrition }
//! allModules[] { id, name, type, flow }   every module of the school
//! modules[]    { id | moduleId, name }    the modules the app shows the user
//! ```
//!
//! An item is one of two things, and nothing in the payload says which:
//!
//! - a *menu slot* such as "Lunch", whose `dates` carry the dish planned for
//!   each day in `menu`, and whose own `name` is the category;
//! - a *product* such as a sandwich, sold as itself on every day it is
//!   available, whose `dates` never carry a `menu`.
//!
//! `offers` has an entry for modules that `modules` leaves out (those meant
//! for other year groups), so names are looked up in `allModules` first.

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
    /// Such as "mealplan", "flex" or "homescreen".
    #[serde(rename = "type")]
    pub kind: Lenient<String>,
    /// Such as "menuPreview" or "lunchOrdering".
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
    /// Keyed by day of the week, "0" for Monday to "6" for Sunday.
    pub days: Lenient<BTreeMap<String, Lenient<Day>>>,
    pub dates: Lenient<BTreeMap<String, Lenient<DateEntry>>>,
}

/// Allergen code → present. Codes containing `:` are sub-classifications.
pub type Allergens = BTreeMap<String, Lenient<bool>>;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Day {
    pub disabled: Lenient<bool>,
}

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
