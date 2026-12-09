//! Turns the raw offer payload into day-by-day menus. Pure, no I/O.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Serialize;

use crate::date::{Date, DateRange, Weekday};
use crate::kanpla::wire;

/// What is on offer on one day. Empty on closed days.
#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct DayMenu {
    pub date: Date,
    pub weekday: Weekday,
    pub dishes: Vec<Dish>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Dish {
    pub name: String,
    /// The section the dish belongs to, such as "Lunch" or "Sandwich".
    pub category: String,
    pub description: String,
    /// Allergen codes present in the dish, such as "milk" or "wheat".
    pub allergens: Vec<String>,
    /// Portion size in grams, when the canteen published one.
    pub portion_grams: Option<f64>,
    /// Absent when the canteen published no nutrition facts.
    pub nutrition: Option<Nutrition>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Nutrition {
    pub per_100g: Nutrients,
    /// `per_100g` scaled to the portion; absent when the portion is unknown.
    pub per_portion: Option<Nutrients>,
}

/// Each value is absent when the canteen did not publish it.
#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Nutrients {
    pub kcal: Option<f64>,
    pub protein_g: Option<f64>,
    pub fat_g: Option<f64>,
    pub saturated_fat_g: Option<f64>,
    pub carbs_g: Option<f64>,
    pub sugar_g: Option<f64>,
    pub fiber_g: Option<f64>,
    pub salt_g: Option<f64>,
}

/// The only basis Kanpla has been seen to use; anything else cannot be scaled.
const PER_100_GRAMS: &str = "100g";

/// One [`DayMenu`] per day in `range`, in order, with everything on offer
/// that day: the dish planned for each menu slot, and each product on sale.
pub fn day_menus(items: &[wire::Lenient<wire::Item>], range: DateRange) -> Vec<DayMenu> {
    let mut dishes_by_day: BTreeMap<Date, Vec<Dish>> =
        range.days().map(|day| (day, Vec::new())).collect();

    for item in items.iter().filter_map(wire::Lenient::get) {
        let Some(dates) = item.dates.get() else {
            continue;
        };
        // A menu slot has a dish planned on at least one day; a product never
        // does. Deciding per item keeps a slot's unplanned days empty instead
        // of listing the slot itself ("Lunch") as a dish.
        let is_product = dates
            .values()
            .filter_map(wire::Lenient::get)
            .all(|entry| entry.menu.get().is_none());

        for (timestamp, entry) in dates {
            let Ok(seconds) = timestamp.parse::<i64>() else {
                continue;
            };
            let date = Date::from_unix_seconds(seconds);
            let (Some(dishes), Some(entry)) = (dishes_by_day.get_mut(&date), entry.get()) else {
                continue;
            };
            if entry.available.copied() == Some(false) {
                continue;
            }
            let dish = if is_product {
                product(item, date.weekday())
            } else {
                entry.menu.get().and_then(|menu| planned_dish(item, menu))
            };
            dishes.extend(dish);
        }
    }

    dishes_by_day
        .into_iter()
        .map(|(date, dishes)| DayMenu {
            date,
            weekday: date.weekday(),
            dishes,
        })
        .collect()
}

/// The dish a menu slot serves on one day, if one is planned.
fn planned_dish(slot: &wire::Item, menu: &wire::Menu) -> Option<Dish> {
    let name = menu.name.get().filter(|name| !name.is_empty())?;

    let facts = menu.nutrition.get();
    let portion_grams = facts
        .and_then(|facts| facts.serving_size.copied())
        .or_else(|| slot.nutrition.get()?.serving_size.copied())
        .filter(|grams| *grams > 0.0);

    Some(Dish {
        name: name.clone(),
        category: slot.name.get().cloned().unwrap_or_default(),
        description: menu.description.get().cloned().unwrap_or_default(),
        allergens: allergens(&menu.allergens),
        portion_grams,
        nutrition: facts.and_then(|facts| nutrition(facts, portion_grams)),
    })
}

/// A product as it is sold on `weekday`, if it is sold then.
fn product(product: &wire::Item, weekday: Weekday) -> Option<Dish> {
    if !is_sold_on(product, weekday) {
        return None;
    }
    let name = product.name.get().filter(|name| !name.is_empty())?;

    let facts = product.nutrition.get();
    let portion_grams = facts
        .and_then(|facts| facts.serving_size.copied())
        .filter(|grams| *grams > 0.0);

    Some(Dish {
        name: name.clone(),
        category: product.category.get().cloned().unwrap_or_default(),
        description: product.description.get().cloned().unwrap_or_default(),
        allergens: allergens(&product.allergens),
        portion_grams,
        nutrition: facts.and_then(|facts| nutrition(facts, portion_grams)),
    })
}

/// Whether the product's weekly schedule includes `weekday`.
///
/// Kanpla marks products available on Saturdays and Sundays even at schools
/// that are closed then, so a weekend counts only when the schedule names it.
fn is_sold_on(product: &wire::Item, weekday: Weekday) -> bool {
    let (key, is_weekend) = match weekday {
        Weekday::Monday => ("0", false),
        Weekday::Tuesday => ("1", false),
        Weekday::Wednesday => ("2", false),
        Weekday::Thursday => ("3", false),
        Weekday::Friday => ("4", false),
        Weekday::Saturday => ("5", true),
        Weekday::Sunday => ("6", true),
    };
    let scheduled = product
        .days
        .get()
        .and_then(|days| days.get(key))
        .and_then(wire::Lenient::get);
    match scheduled {
        Some(day) => day.disabled.copied() != Some(true),
        None => !is_weekend,
    }
}

/// Top-level allergen codes that are flagged present, in alphabetical order.
fn allergens(allergens: &wire::Lenient<wire::Allergens>) -> Vec<String> {
    allergens
        .get()
        .into_iter()
        .flatten()
        .filter(|(code, present)| present.copied() == Some(true) && !code.contains(':'))
        .map(|(code, _)| code.clone())
        .collect()
}

fn nutrition(facts: &wire::Nutrition, portion_grams: Option<f64>) -> Option<Nutrition> {
    if facts
        .serving_basis
        .get()
        .is_some_and(|basis| basis != PER_100_GRAMS)
    {
        return None;
    }
    let per_100g = Nutrients {
        kcal: facts.energy.copied(),
        protein_g: facts.protein.copied(),
        fat_g: facts.fat.copied(),
        saturated_fat_g: facts.fat_saturated.copied(),
        carbs_g: facts.carbohydrates.copied(),
        sugar_g: facts.sugar.copied(),
        fiber_g: facts.fibre.copied(),
        salt_g: facts.salt.copied(),
    };
    if per_100g.is_empty() {
        return None;
    }
    let per_portion = portion_grams.map(|grams| per_100g.scaled(grams / 100.0));
    Some(Nutrition {
        per_100g,
        per_portion,
    })
}

impl Nutrients {
    fn is_empty(&self) -> bool {
        let Self {
            kcal,
            protein_g,
            fat_g,
            saturated_fat_g,
            carbs_g,
            sugar_g,
            fiber_g,
            salt_g,
        } = self;
        [
            kcal,
            protein_g,
            fat_g,
            saturated_fat_g,
            carbs_g,
            sugar_g,
            fiber_g,
            salt_g,
        ]
        .into_iter()
        .all(Option::is_none)
    }

    /// Scales every value, rounding energy to whole kcal and the rest to one
    /// decimal.
    fn scaled(&self, factor: f64) -> Self {
        let grams = |value: Option<f64>| value.map(|value| (value * factor * 10.0).round() / 10.0);
        Self {
            kcal: self.kcal.map(|kcal| (kcal * factor).round()),
            protein_g: grams(self.protein_g),
            fat_g: grams(self.fat_g),
            saturated_fat_g: grams(self.saturated_fat_g),
            carbs_g: grams(self.carbs_g),
            sugar_g: grams(self.sugar_g),
            fiber_g: grams(self.fiber_g),
            salt_g: grams(self.salt_g),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_items(module_id: &str) -> Vec<wire::Lenient<wire::Item>> {
        let mut frontend: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/frontend.json")).unwrap();
        let offer: wire::Offer =
            serde_json::from_value(frontend["offers"][module_id].take()).unwrap();
        offer.items
    }

    fn menus_of(module_id: &str, first: &str, last: &str) -> Vec<DayMenu> {
        let range = DateRange::new(first.parse().unwrap(), last.parse().unwrap()).unwrap();
        day_menus(&fixture_items(module_id), range)
    }

    fn menus(first: &str, last: &str) -> Vec<DayMenu> {
        menus_of("mod-hq", first, last)
    }

    fn names(day: &DayMenu) -> Vec<&str> {
        day.dishes.iter().map(|dish| dish.name.as_str()).collect()
    }

    #[test]
    fn collects_every_category_for_a_day() {
        let days = menus("2026-10-16", "2026-10-16");
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].weekday, Weekday::Friday);
        assert_eq!(
            names(&days[0]),
            ["Fried calamares", "Tomato soup", "Sparkling water"]
        );
        assert_eq!(days[0].dishes[1].category, "Soup");
    }

    #[test]
    fn maps_allergens_and_nutrition() {
        let days = menus("2026-10-16", "2026-10-16");
        let calamares = &days[0].dishes[0];

        // `egg` is false and `wheat:rye` is a sub-classification.
        assert_eq!(calamares.allergens, ["milk", "molluscs", "wheat"]);
        // The dish's own serving size wins over the category's 350 g.
        assert_eq!(calamares.portion_grams, Some(400.0));

        let nutrition = calamares.nutrition.as_ref().unwrap();
        assert_eq!(nutrition.per_100g.kcal, Some(175.0));
        assert_eq!(nutrition.per_100g.sugar_g, None);
        let portion = nutrition.per_portion.as_ref().unwrap();
        assert_eq!(portion.kcal, Some(700.0));
        assert_eq!(portion.protein_g, Some(23.6));
        assert_eq!(portion.salt_g, Some(3.6));
        assert_eq!(portion.sugar_g, None);
    }

    #[test]
    fn falls_back_to_the_category_portion() {
        let days = menus("2026-10-17", "2026-10-17");
        let lasagne = &days[0].dishes[0];
        assert_eq!(lasagne.portion_grams, Some(350.0));
        let portion = lasagne.nutrition.as_ref().unwrap().per_portion.as_ref();
        assert_eq!(portion.unwrap().kcal, Some(525.0));
    }

    #[test]
    fn omits_nutrition_it_cannot_interpret() {
        let days = menus("2026-10-16", "2026-10-16");
        // Not per 100 g, so the numbers cannot be trusted or scaled.
        assert_eq!(days[0].dishes[1].nutrition, None);
        // No nutrition published at all.
        assert_eq!(days[0].dishes[2].nutrition, None);
        assert_eq!(days[0].dishes[2].portion_grams, None);
    }

    #[test]
    fn skips_unassigned_and_unavailable_days() {
        let days = menus("2026-10-16", "2026-10-20");
        let per_day: Vec<usize> = days.iter().map(|day| day.dishes.len()).collect();
        // Fri: three dishes. Sat: lasagne. Sun: no menu assigned.
        // Mon: marked unavailable. Tue: available, but no menu assigned.
        assert_eq!(per_day, [3, 1, 0, 0, 0]);
        assert_eq!(days[4].date.to_string(), "2026-10-20");
    }

    #[test]
    fn lists_products_on_the_days_they_are_sold() {
        // Friday to Monday.
        let days = menus_of("mod-shop", "2026-10-16", "2026-10-19");
        let per_day: Vec<Vec<&str>> = days.iter().map(names).collect();
        assert_eq!(
            per_day,
            [
                // The bun's schedule disables Friday; the crisps are sold out.
                vec!["Chicken sandwich"],
                // Flagged available, but only the stall is scheduled.
                vec!["Weekend stall"],
                vec![],
                vec!["Chicken sandwich", "Monday bun"],
            ]
        );
    }

    #[test]
    fn describes_a_product_from_its_own_fields() {
        let days = menus_of("mod-shop", "2026-10-16", "2026-10-16");
        let sandwich = &days[0].dishes[0];
        assert_eq!(sandwich.category, "Sandwich");
        assert_eq!(sandwich.description, "With curry dressing");
        assert_eq!(sandwich.allergens, ["wheat"]);
        assert_eq!(sandwich.nutrition, None);
    }

    #[test]
    fn a_menu_slot_is_never_listed_as_a_product() {
        // A Tuesday on which "Main dish" is available with no dish planned.
        let days = menus("2026-10-20", "2026-10-20");
        assert!(days[0].dishes.is_empty());
    }

    #[test]
    fn serialises_with_plain_field_names() {
        let days = menus("2026-10-17", "2026-10-17");
        let json = serde_json::to_value(&days[0]).unwrap();
        assert_eq!(json["date"], "2026-10-17");
        assert_eq!(json["weekday"], "Saturday");
        assert_eq!(json["dishes"][0]["nutrition"]["per_100g"]["kcal"], 150.0);
        assert!(json["dishes"][0]["nutrition"]["per_100g"]["fat_g"].is_null());
    }
}
