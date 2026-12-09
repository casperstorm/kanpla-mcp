//! Turns the raw payload into a summary of the account. Pure, no I/O.

use schemars::JsonSchema;
use serde::Serialize;

use crate::kanpla::wire;

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Account {
    /// The money on the account, one entry per currency.
    pub balances: Vec<Balance>,
    /// The people orders can be placed for.
    pub people: Vec<Person>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Balance {
    /// ISO 4217 code, such as `DKK`.
    pub currency: String,
    /// A decimal amount in that currency, such as `123.45`.
    pub amount: String,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Person {
    /// The name as Kanpla displays it.
    pub display_name: String,
    /// The group the person belongs to, such as a class or a department.
    pub group: Option<String>,
    /// The school, workplace or other site the person belongs to.
    pub site: Option<String>,
}

pub fn account(frontend: &wire::Frontend) -> Account {
    let balances = frontend
        .user
        .get()
        .and_then(|user| user.balances.get())
        .into_iter()
        .flatten()
        .filter_map(|(currency, hundredths)| {
            Some(Balance {
                currency: currency.clone(),
                amount: decimal(hundredths.copied()?),
            })
        })
        .collect();

    // `children` lists everyone on the account; `child` is the one the app
    // has selected, and stands in when the list is absent.
    let listed = frontend.children.get().map(|children| {
        children
            .iter()
            .filter_map(wire::Lenient::get)
            .filter_map(person)
            .collect::<Vec<_>>()
    });
    let people = listed
        .filter(|people| !people.is_empty())
        .unwrap_or_else(|| frontend.child.get().and_then(person).into_iter().collect());

    Account { balances, people }
}

fn person(child: &wire::Child) -> Option<Person> {
    let text = |field: &wire::Lenient<String>| field.get().filter(|text| !text.is_empty()).cloned();
    Some(Person {
        display_name: text(&child.display_name)?,
        group: text(&child.group_name),
        site: text(&child.school_name),
    })
}

/// Kanpla sends money in hundredths of the currency unit, as far as has been
/// seen: that is how DKK amounts arrive. Other currencies are unverified.
fn decimal(hundredths: i64) -> String {
    let sign = if hundredths < 0 { "-" } else { "" };
    let magnitude = hundredths.unsigned_abs();
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frontend(json: &str) -> wire::Frontend {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn formats_hundredths_as_decimals() {
        assert_eq!(decimal(12345), "123.45");
        assert_eq!(decimal(5), "0.05");
        assert_eq!(decimal(0), "0.00");
        assert_eq!(decimal(-1250), "-12.50");
    }

    #[test]
    fn summarises_the_fixture_account() {
        let account = account(&frontend(include_str!("../tests/fixtures/frontend.json")));
        assert_eq!(
            account.balances,
            [Balance {
                currency: "DKK".to_owned(),
                amount: "123.45".to_owned(),
            }]
        );
        let names: Vec<&str> = account
            .people
            .iter()
            .map(|person| person.display_name.as_str())
            .collect();
        assert_eq!(names, ["Sam T.", "Alex T."]);
        assert_eq!(account.people[0].group.as_deref(), Some("7A"));
        assert_eq!(account.people[0].site.as_deref(), Some("Test School"));
        assert_eq!(account.people[1].group, None);
    }

    #[test]
    fn falls_back_to_the_selected_person() {
        let account = account(&frontend(
            r#"{ "offers": {}, "child": { "displayName": "Sam T." }, "children": "nope" }"#,
        ));
        assert_eq!(account.people.len(), 1);
        assert!(account.balances.is_empty());
    }

    #[test]
    fn serialises_without_identifiers_or_full_names() {
        let account = account(&frontend(include_str!("../tests/fixtures/frontend.json")));
        let json = serde_json::to_string(&account).unwrap();
        for hidden in ["Samantha", "child-1", "user-1", "example.com"] {
            assert!(!json.contains(hidden), "{hidden} in {json}");
        }
    }
}
