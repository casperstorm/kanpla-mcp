use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, ORIGIN, REFERER};
use reqwest::{Response, StatusCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use tokio::sync::Mutex;

use super::auth::{self, Session};
use super::http::{decode, read_body, send};
use super::wire;
use crate::config::Config;
use crate::date::DateRange;
use crate::error::{Error, Operation};
use crate::menu::{self, DayMenu};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The frontend payload carries weeks of menus for every module.
const MAX_FRONTEND_BYTES: usize = 32 * 1024 * 1024;

/// A canteen, shop or other section of the school's Kanpla site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "`module_id` is the name the tools accept and return"
)]
pub struct Module {
    pub module_id: String,
    pub name: String,
    /// Kanpla's module type, such as "flex", "mealplan" or "homescreen".
    pub kind: Option<String>,
    /// How the module is used, such as "menuPreview" or "lunchOrdering".
    pub flow: Option<String>,
}

/// The flow of a module that exists to show the planned menu.
const MENU_PREVIEW: &str = "menuPreview";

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
            origin: config.base.origin().ascii_serialization(),
            config,
            session: Mutex::new(None),
        })
    }

    /// The modules available to the account.
    pub async fn modules(&self) -> Result<Vec<Module>, Error> {
        Ok(modules(&self.load_frontend().await?))
    }

    /// The menu for `range` in the requested module, falling back to
    /// `KANPLA_MODULE_ID` and then to the obvious choice; see
    /// [`select_module`].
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

    async fn load_frontend(&self) -> Result<wire::Frontend, Error> {
        const DURING: Operation = Operation::LoadFrontend;

        let mut response = self.request_frontend().await?;
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            // The token may have been revoked early; sign in afresh, once.
            *self.session.lock().await = None;
            response = self.request_frontend().await?;
        }

        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status {
                during: DURING,
                status: status.as_u16(),
            });
        }
        let body = read_body(response, DURING, MAX_FRONTEND_BYTES).await?;
        decode(&body, DURING).inspect_err(|error| {
            // The tool error stays terse; the detail a maintainer needs goes
            // to the log, which the model does not see.
            if let Error::Decode { source, .. } = error {
                eprintln!("kanpla-mcp: could not parse the load/frontend response: {source}");
            }
        })
    }

    async fn request_frontend(&self) -> Result<Response, Error> {
        let request = {
            let mut slot = self.session.lock().await;
            let session = match slot.take() {
                Some(session) if session.is_fresh() => session,
                stale => self.authenticate(stale).await?,
            };
            let body = json!({
                "userId": session.user_id,
                "url": "app",
                "language": self.config.language,
            });
            let request = self
                .http
                .post(&self.frontend_url)
                .bearer_auth(session.id_token.expose())
                .header(CONTENT_TYPE, "application/json")
                .header("kanpla-app-env", "PROD")
                .header("kanpla-auth-provider", "GAuth")
                // The backend derives the tenant from `Origin` and answers
                // 500 "Invalid URL" without it.
                .header(ORIGIN, &self.origin)
                .header(REFERER, self.config.base.as_str())
                .body(body.to_string());
            *slot = Some(session);
            request
        };
        send(request, Operation::LoadFrontend).await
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

/// Every module that has offers, described from `allModules` and, failing
/// that, from `modules`.
fn modules(frontend: &wire::Frontend) -> Vec<Module> {
    let describe = |module_id: &str| {
        listed(&frontend.all_modules)
            .chain(listed(&frontend.modules))
            .find(|module| {
                let id = module.id.get().or(module.module_id.get());
                id.is_some_and(|id| id == module_id)
            })
    };

    frontend
        .offers
        .keys()
        .map(|module_id| {
            let described = describe(module_id);
            let field = |field: fn(&wire::Module) -> &wire::Lenient<String>| {
                described.and_then(|module| field(module).get().cloned())
            };
            Module {
                name: field(|module| &module.name).unwrap_or_else(|| module_id.clone()),
                kind: field(|module| &module.kind),
                flow: field(|module| &module.flow),
                module_id: module_id.clone(),
            }
        })
        .collect()
}

fn listed(
    list: &wire::Lenient<Vec<wire::Lenient<wire::Module>>>,
) -> impl Iterator<Item = &wire::Module> {
    list.get()
        .into_iter()
        .flatten()
        .filter_map(wire::Lenient::get)
}

/// Picks the requested module. With none requested, picks the only module,
/// or else the only one whose flow is a menu preview; any other situation is
/// ambiguous and reported with the choices.
fn select_module(mut available: Vec<Module>, requested: Option<&str>) -> Result<Module, Error> {
    let position = match requested {
        Some(requested) => available
            .iter()
            .position(|module| module.module_id == requested)
            .ok_or_else(|| requested.to_owned()),
        None if available.len() == 1 => Ok(0),
        None => {
            let mut previews = available
                .iter()
                .enumerate()
                .filter(|(_, module)| module.flow.as_deref() == Some(MENU_PREVIEW));
            match (previews.next(), previews.next()) {
                (Some((position, _)), None) => Ok(position),
                _ => return Err(Error::NoModuleSelected { available }),
            }
        }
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

    fn preview(module_id: &str) -> Module {
        Module {
            flow: Some(MENU_PREVIEW.to_owned()),
            ..module(module_id, module_id)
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
            ..module("mod-shop", "School shop")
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
    fn selects_the_requested_module() {
        let selected = select_module(modules(&fixture()), Some("mod-shop")).unwrap();
        assert_eq!(selected.name, "School shop");
    }

    #[test]
    fn selects_the_only_module_when_none_is_requested() {
        let only = vec![module("solo", "Solo")];
        assert_eq!(select_module(only, None).unwrap().module_id, "solo");
    }

    #[test]
    fn prefers_the_only_menu_preview_when_none_is_requested() {
        let selected = select_module(modules(&fixture()), None).unwrap();
        assert_eq!(selected.module_id, "mod-hq");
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

        // Two menu previews are as ambiguous as none.
        let previews = vec![preview("a"), preview("b"), module("c", "Gamma")];
        assert!(matches!(
            select_module(previews, None),
            Err(Error::NoModuleSelected { .. })
        ));

        let error = select_module(plain(), Some("nope")).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("module \"nope\" is not available")
        );
    }
}
