//! Configuration, read from environment variables.

use std::fmt;

use reqwest::Url;

use crate::secret::Secret;

const DEFAULT_BASE: &str = "https://app.kanpla.io";
const DEFAULT_LANGUAGE: &str = "en";

#[derive(Debug)]
pub struct Config {
    /// The public Firebase client key of the Kanpla web app.
    pub firebase_api_key: Secret,
    pub email: String,
    pub password: Secret,
    /// The module used when a tool call does not name one.
    pub default_module: Option<String>,
    /// Origin of the Kanpla web app; always `https`.
    pub base: Url,
    /// Language code for menu text, such as `en` or `da`.
    pub language: String,
}

/// Every problem found in the configuration, so they can be fixed in one go.
#[derive(Debug, PartialEq, Eq)]
pub struct ConfigError {
    problems: Vec<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid Kanpla configuration: {}",
            self.problems.join("; ")
        )
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Builds the configuration from any variable source. Values are trimmed,
    /// and empty ones count as unset, so `KANPLA_MODULE_ID=` is fine. The
    /// password alone is taken verbatim, since spaces may be part of it.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let mut problems = Vec::new();
        let mut require = |name: &str| {
            let value = get(name);
            if value.is_none() {
                problems.push(format!("{name} is required"));
            }
            value
        };

        let firebase_api_key = require("KANPLA_FIREBASE_API_KEY");
        let email = require("KANPLA_EMAIL");
        let password = lookup("KANPLA_PASSWORD").filter(|password| !password.is_empty());
        if password.is_none() {
            problems.push("KANPLA_PASSWORD is required".to_owned());
        }

        let base = parse_base(get("KANPLA_BASE").as_deref().unwrap_or(DEFAULT_BASE))
            .map_err(|problem| problems.push(problem))
            .ok();

        let language = get("KANPLA_LANGUAGE").unwrap_or_else(|| DEFAULT_LANGUAGE.to_owned());
        if !is_language_code(&language) {
            problems.push("KANPLA_LANGUAGE must be a language code such as `en` or `da`".into());
        }

        match (firebase_api_key, email, password, base) {
            (Some(firebase_api_key), Some(email), Some(password), Some(base))
                if problems.is_empty() =>
            {
                Ok(Self {
                    firebase_api_key: Secret::new(firebase_api_key),
                    email,
                    password: Secret::new(password),
                    default_module: get("KANPLA_MODULE_ID"),
                    base,
                    language,
                })
            }
            _ => Err(ConfigError { problems }),
        }
    }
}

/// Accepts only a bare `https` origin. The bearer token is sent to this host,
/// so plain HTTP, embedded credentials and stray paths are all rejected.
fn parse_base(value: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|_| "KANPLA_BASE is not a valid URL".to_owned())?;
    let is_bare_origin = url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();

    if url.scheme() != "https" {
        Err("KANPLA_BASE must use https".to_owned())
    } else if !is_bare_origin {
        Err("KANPLA_BASE must be a bare origin such as https://app.kanpla.io".to_owned())
    } else {
        Ok(url)
    }
}

fn is_language_code(value: &str) -> bool {
    (2..=10).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    const REQUIRED: [(&str, &str); 3] = [
        ("KANPLA_FIREBASE_API_KEY", "AIzaKey"),
        ("KANPLA_EMAIL", "me@example.com"),
        ("KANPLA_PASSWORD", "pw"),
    ];

    fn with(extra: &[(&'static str, &'static str)]) -> Result<Config, ConfigError> {
        let mut vars = REQUIRED.to_vec();
        vars.extend_from_slice(extra);
        config(&vars)
    }

    #[test]
    fn applies_defaults() {
        let config = with(&[]).unwrap();
        assert_eq!(config.base.as_str(), "https://app.kanpla.io/");
        assert_eq!(config.language, "en");
        assert_eq!(config.default_module, None);
        assert_eq!(config.password.expose(), "pw");
    }

    #[test]
    fn empty_values_count_as_unset() {
        let config = with(&[("KANPLA_MODULE_ID", "  "), ("KANPLA_LANGUAGE", "")]).unwrap();
        assert_eq!(config.default_module, None);
        assert_eq!(config.language, "en");
    }

    #[test]
    fn password_is_not_trimmed() {
        let config = config(&[
            ("KANPLA_FIREBASE_API_KEY", " AIzaKey\n"),
            ("KANPLA_EMAIL", "me@example.com"),
            ("KANPLA_PASSWORD", " spaced out "),
        ])
        .unwrap();
        assert_eq!(config.firebase_api_key.expose(), "AIzaKey");
        assert_eq!(config.password.expose(), " spaced out ");
    }

    #[test]
    fn reports_every_missing_variable() {
        let error = config(&[]).unwrap_err();
        assert_eq!(error.problems.len(), 3);
        assert!(error.to_string().contains("KANPLA_PASSWORD is required"));
    }

    #[test]
    fn base_must_be_a_bare_https_origin() {
        for bad in [
            "http://app.kanpla.io",
            "https://user:pw@app.kanpla.io",
            "https://app.kanpla.io/some/path",
            "https://app.kanpla.io/?x=1",
            "not a url",
        ] {
            assert!(with(&[("KANPLA_BASE", bad)]).is_err(), "{bad} was accepted");
        }
        assert!(with(&[("KANPLA_BASE", "https://eu.kanpla.io/")]).is_ok());
    }

    #[test]
    fn rejects_odd_language_codes() {
        assert!(with(&[("KANPLA_LANGUAGE", "en\"}")]).is_err());
        assert!(with(&[("KANPLA_LANGUAGE", "en-GB")]).is_ok());
    }

    #[test]
    fn debug_output_hides_secrets() {
        let debug = format!("{:?}", with(&[]).unwrap());
        assert!(!debug.contains("AIzaKey"));
        assert!(!debug.contains("\"pw\""));
    }
}
