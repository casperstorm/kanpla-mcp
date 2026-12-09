use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, ORIGIN, REFERER};
use reqwest::{Response, StatusCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::auth::{self, Session};
use super::http::{decode, read_body, send};
use super::wire;
use crate::account::{self, Account};
use crate::config::Config;
use crate::date::DateRange;
use crate::error::{Error, Operation};
use crate::menu::{self, DayMenu};
use crate::orders::{self, Order};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The frontend payload carries weeks of menus for every module.
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// A canteen, shop or other section of a Kanpla site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "`module_id` is the name the tools accept and return"
)]
pub struct Module {
    pub module_id: String,
    pub name: String,
    /// Kanpla's `type` label for the module, passed through unchanged.
    pub kind: Option<String>,
    /// Kanpla's `flow` label for the module, passed through unchanged.
    pub flow: Option<String>,
}

/// The menu of one module over a range of days.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ModuleMenu {
    pub module: Module,
    pub days: Vec<DayMenu>,
}

/// A signed-in, read-only view of one Kanpla account.
#[derive(Debug)]
pub struct Client {
    http: reqwest::Client,
    config: Config,
    frontend_url: String,
    orders_url: String,
    origin: String,
    /// Holding the lock while authenticating means concurrent tool calls wait
    /// for one sign-in instead of each starting their own.
    session: Mutex<Option<Session>>,
}

impl Client {
    pub fn new(config: Config) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .https_only(true)
            // A redirect would forward the bearer token to wherever it points.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("kanpla-mcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Error::HttpClient)?;

        Ok(Self {
            http,
            // `Config` guarantees a bare origin, whose string form ends in `/`.
            frontend_url: format!("{}api/internal/load/frontend", config.base),
            orders_url: format!("{}api/internal/load/orderHistory", config.base),
            origin: config.base.origin().ascii_serialization(),
            config,
            session: Mutex::new(None),
        })
    }

    /// The account's balance and the people it covers.
    pub async fn account(&self) -> Result<Account, Error> {
        Ok(account::account(&self.load_frontend().await?))
    }

    /// The modules available to the account.
    pub async fn modules(&self) -> Result<Vec<Module>, Error> {
        Ok(modules(&self.load_frontend().await?))
    }

    /// The menu for `range` in the requested module, falling back to
    /// `KANPLA_MODULE_ID` and then to the account's only module.
    pub async fn menu(
        &self,
        module_id: Option<&str>,
        range: DateRange,
    ) -> Result<ModuleMenu, Error> {
        let frontend = self.load_frontend().await?;
        let requested = module_id.or(self.config.default_module.as_deref());
        let module = select_module(modules(&frontend), requested)?;
        let items = frontend
            .offers
            .get(&module.module_id)
            .and_then(wire::Lenient::get)
            .map_or(&[][..], |offer| &offer.items);

        Ok(ModuleMenu {
            days: menu::day_menus(items, range),
            module,
        })
    }

    /// What is ordered on the account for the days in `range`.
    pub async fn orders(&self, range: DateRange) -> Result<Vec<Order>, Error> {
        let frontend = self.load_frontend().await?;
        let module_ids = orders::requested_module_ids(&frontend);
        if module_ids.is_empty() {
            return Ok(Vec::new());
        }
        let query = order_query(&frontend, &module_ids, range)?;
        let history: wire::OrderHistory = self
            .load(&self.orders_url, Operation::LoadOrders, &|user_id| {
                let mut query = query.clone();
                query["userId"] = json!(user_id);
                query
            })
            .await?;
        Ok(orders::orders(&history, range, |module_id| {
            describe(&frontend, module_id)
        }))
    }

    async fn load_frontend(&self) -> Result<wire::Frontend, Error> {
        let body = |user_id: &str| {
            json!({
                "userId": user_id,
                "url": "app",
                "language": self.config.language,
            })
        };
        self.load(&self.frontend_url, Operation::LoadFrontend, &body)
            .await
    }

    /// Posts `body`, which is built from the signed-in user's id, and decodes
    /// the JSON answer.
    async fn load<T: DeserializeOwned>(
        &self,
        url: &str,
        during: Operation,
        body: &(dyn Fn(&str) -> Value + Sync),
    ) -> Result<T, Error> {
        let mut response = self.request(url, during, body).await?;
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            // The token may have been revoked early; sign in afresh, once.
            *self.session.lock().await = None;
            response = self.request(url, during, body).await?;
        }

        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status {
                during,
                status: status.as_u16(),
            });
        }
        let body = read_body(response, during, MAX_RESPONSE_BYTES).await?;
        decode(&body, during).inspect_err(|error| {
            // The tool error stays terse; the detail a maintainer needs goes
            // to the log, which the model does not see.
            if let Error::Decode { source, .. } = error {
                eprintln!("kanpla-mcp: {during}: could not parse the response: {source}");
            }
        })
    }

    async fn request(
        &self,
        url: &str,
        during: Operation,
        body: &(dyn Fn(&str) -> Value + Sync),
    ) -> Result<Response, Error> {
        let request = {
            let mut slot = self.session.lock().await;
            let session = match slot.take() {
                Some(session) if session.is_fresh() => session,
                stale => self.authenticate(stale).await?,
            };
            let request = self
                .http
                .post(url)
                .bearer_auth(session.id_token.expose())
                .header(CONTENT_TYPE, "application/json")
                .header("kanpla-app-env", "PROD")
                .header("kanpla-auth-provider", "GAuth")
                // The backend derives the tenant from `Origin` and answers
                // 500 "Invalid URL" without it.
                .header(ORIGIN, &self.origin)
                .header(REFERER, self.config.base.as_str())
                .body(body(&session.user_id).to_string());
            *slot = Some(session);
            request
        };
        send(request, during).await
    }

    /// Refreshes a stale session, or signs in with the password when there is
    /// none or the refresh token is no longer accepted.
    async fn authenticate(&self, stale: Option<Session>) -> Result<Session, Error> {
        if let Some(stale) = stale
            && let Ok(session) = auth::refresh(&self.http, &self.config, stale).await
        {
            return Ok(session);
        }
        auth::sign_in(&self.http, &self.config).await
    }
}

/// Every module that has offers.
fn modules(frontend: &wire::Frontend) -> Vec<Module> {
    frontend
        .offers
        .keys()
        .map(|module_id| describe(frontend, module_id))
        .collect()
}

/// The module with this id, described from `allModules` and, failing that,
/// from `modules`. A module in neither is named by its id.
fn describe(frontend: &wire::Frontend, module_id: &str) -> Module {
    let described = listed(&frontend.all_modules)
        .chain(listed(&frontend.modules))
        .find(|module| {
            let id = module.id.get().or(module.module_id.get());
            id.is_some_and(|id| id == module_id)
        });
    let field = |field: fn(&wire::Module) -> &wire::Lenient<String>| {
        described.and_then(|module| field(module).get().cloned())
    };
    Module {
        name: field(|module| &module.name).unwrap_or_else(|| module_id.to_owned()),
        kind: field(|module| &module.kind),
        flow: field(|module| &module.flow),
        module_id: module_id.to_owned(),
    }
}

/// The `load/orderHistory` request body, as the web app sends it, without the
/// user id.
///
/// The site and partner ids appear under both `child` and `school`; either
/// place will do.
///
/// The app only ever asks for whole months, so how the backend treats the
/// two ends of a short range is unknown. The request therefore covers a day
/// more on each side, and [`orders::orders`] keeps the days that were asked
/// for.
fn order_query(
    frontend: &wire::Frontend,
    module_ids: &[String],
    range: DateRange,
) -> Result<Value, Error> {
    let child = frontend.child.get();
    let school = frontend.school.get();
    let school_id = child
        .and_then(|child| child.school_id.get())
        .or_else(|| school?.id.get())
        .ok_or(Error::MissingAccountDetail {
            detail: "a school id",
        })?;
    let partner_id = school
        .and_then(|school| school.partner_id.get())
        .or_else(|| child?.partner_id.get())
        .ok_or(Error::MissingAccountDetail {
            detail: "a partner id",
        })?;
    let group_name = child.and_then(|child| child.group_name.get());

    Ok(json!({
        "fromDate": range.first().previous().to_string(),
        "toDate": range.last().next().to_string(),
        "moduleIds": module_ids,
        "schoolId": school_id,
        "partnerId": partner_id,
        "groupName": group_name.map_or("", String::as_str),
        "viewEmployeeOrders": false,
        "meetingView": false,
    }))
}

fn listed(
    list: &wire::Lenient<Vec<wire::Lenient<wire::Module>>>,
) -> impl Iterator<Item = &wire::Module> {
    list.get()
        .into_iter()
        .flatten()
        .filter_map(wire::Lenient::get)
}

fn select_module(mut available: Vec<Module>, requested: Option<&str>) -> Result<Module, Error> {
    let position = match requested {
        Some(requested) => available
            .iter()
            .position(|module| module.module_id == requested)
            .ok_or_else(|| requested.to_owned()),
        None if available.len() == 1 => Ok(0),
        None => return Err(Error::NoModuleSelected { available }),
    };
    match position {
        Ok(position) => Ok(available.swap_remove(position)),
        Err(requested) => Err(Error::UnknownModule {
            requested,
            available,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> wire::Frontend {
        serde_json::from_str(include_str!("../../tests/fixtures/frontend.json")).unwrap()
    }

    fn module(module_id: &str, name: &str) -> Module {
        Module {
            module_id: module_id.to_owned(),
            name: name.to_owned(),
            kind: None,
            flow: None,
        }
    }

    #[test]
    fn describes_modules_from_both_lists() {
        let hq = Module {
            kind: Some("flex".to_owned()),
            flow: Some("menuPreview".to_owned()),
            ..module("mod-hq", "HQ Canteen")
        };
        let shop = Module {
            kind: Some("mealplan".to_owned()),
            ..module("mod-shop", "Kiosk")
        };
        assert_eq!(
            modules(&fixture()),
            // The café is only in `modules`, the shop only in `allModules`.
            [module("mod-cafe", "Café"), hq, shop]
        );
    }

    #[test]
    fn unnamed_modules_fall_back_to_their_id() {
        let frontend: wire::Frontend =
            serde_json::from_str(r#"{ "offers": { "abc": {} } }"#).unwrap();
        assert_eq!(modules(&frontend), [module("abc", "abc")]);
    }

    #[test]
    fn builds_the_order_query_the_app_sends() {
        let range =
            DateRange::new("2026-12-01".parse().unwrap(), "2026-12-31".parse().unwrap()).unwrap();
        let query = order_query(&fixture(), &["a".to_owned()], range).unwrap();
        assert_eq!(
            query,
            json!({
                "fromDate": "2026-11-30",
                "toDate": "2027-01-01",
                "moduleIds": ["a"],
                "schoolId": "site-1",
                "partnerId": "partner-1",
                "groupName": "7A",
                "viewEmployeeOrders": false,
                "meetingView": false,
            })
        );
    }

    #[test]
    fn an_order_query_needs_the_site_and_partner() {
        let bare: wire::Frontend = serde_json::from_str("{}").unwrap();
        let range = DateRange::single("2026-12-01".parse().unwrap());
        let error = order_query(&bare, &[], range).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Kanpla's account data does not include a school id, which this request needs"
        );
    }

    #[test]
    fn describes_a_module_that_has_no_offers() {
        assert_eq!(describe(&fixture(), "mod-till").name, "Till");
        assert_eq!(describe(&fixture(), "gone").name, "gone");
    }

    #[test]
    fn selects_the_requested_module() {
        let selected = select_module(modules(&fixture()), Some("mod-shop")).unwrap();
        assert_eq!(selected.name, "Kiosk");
    }

    #[test]
    fn selects_the_only_module_when_none_is_requested() {
        let only = vec![module("solo", "Solo")];
        assert_eq!(select_module(only, None).unwrap().module_id, "solo");
    }

    #[test]
    fn explains_how_to_choose_between_modules() {
        let plain = || vec![module("a", "Alpha"), module("b", "Beta")];
        let error = select_module(plain(), None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "no module selected; pass module_id or set KANPLA_MODULE_ID. \
             Available modules: a (\"Alpha\"), b (\"Beta\")"
        );

        let error = select_module(plain(), Some("nope")).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("module \"nope\" is not available")
        );
    }
}
