//! The crate's error type.
//!
//! `Display` output is shown to the model as a tool error, so every message is
//! written here by hand: it never contains credentials, tokens, or raw text
//! from an upstream response.

use std::fmt;

use crate::config::ConfigError;
use crate::kanpla::Module;

/// The upstream call that was in progress when an error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    SignIn,
    RefreshToken,
    LoadFrontend,
    LoadOrders,
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SignIn => "Kanpla sign-in",
            Self::RefreshToken => "Kanpla token refresh",
            Self::LoadFrontend => "loading Kanpla data",
            Self::LoadOrders => "loading Kanpla orders",
        })
    }
}

#[derive(Debug)]
pub enum Error {
    /// The environment configuration is missing or invalid.
    Config(ConfigError),
    /// The HTTP client could not be constructed.
    HttpClient(reqwest::Error),
    /// The request never produced a response (DNS, TLS, timeout, ...).
    Transport {
        during: Operation,
        source: reqwest::Error,
    },
    /// The server answered with a non-success status.
    Status { during: Operation, status: u16 },
    /// Firebase refused the credentials; `reason` is its sanitised error code.
    LoginRejected { reason: String },
    /// The response body exceeded the size limit.
    ResponseTooLarge { during: Operation },
    /// The response body was not the JSON we expected.
    Decode {
        during: Operation,
        source: serde_json::Error,
    },
    /// The account data lacks something a request needs.
    MissingAccountDetail { detail: &'static str },
    /// No module was given and none could be chosen automatically.
    NoModuleSelected { available: Vec<Module> },
    /// The requested module is not among the account's modules.
    UnknownModule {
        requested: String,
        available: Vec<Module>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => error.fmt(f),
            Self::HttpClient(_) => f.write_str("could not set up the HTTPS client"),
            Self::Transport { during, source } => {
                let cause = if source.is_timeout() {
                    "the request timed out"
                } else if source.is_connect() {
                    "could not connect"
                } else {
                    "the request failed"
                };
                write!(f, "{during} failed: {cause}")
            }
            Self::Status { during, status } => {
                write!(f, "{during} failed: the server answered HTTP {status}")?;
                if *during == Operation::SignIn {
                    f.write_str("; check KANPLA_FIREBASE_API_KEY")?;
                }
                Ok(())
            }
            Self::LoginRejected { reason } => write!(
                f,
                "Kanpla sign-in was rejected ({reason}); check KANPLA_EMAIL, \
                 KANPLA_PASSWORD and KANPLA_FIREBASE_API_KEY"
            ),
            Self::ResponseTooLarge { during } => {
                write!(f, "{during} failed: the response was too large")
            }
            Self::Decode { during, source } => write!(
                f,
                "{during} failed: unexpected response format (line {}, column {})",
                source.line(),
                source.column()
            ),
            Self::MissingAccountDetail { detail } => write!(
                f,
                "Kanpla's account data does not include {detail}, which this request needs"
            ),
            Self::NoModuleSelected { available } => {
                f.write_str("no module selected; pass module_id or set KANPLA_MODULE_ID. ")?;
                write_available(f, available)
            }
            Self::UnknownModule {
                requested,
                available,
            } => {
                write!(f, "module {requested:?} is not available to this account. ")?;
                write_available(f, available)
            }
        }
    }
}

fn write_available(f: &mut fmt::Formatter<'_>, modules: &[Module]) -> fmt::Result {
    if modules.is_empty() {
        return f.write_str("The account has no modules.");
    }
    f.write_str("Available modules: ")?;
    for (index, module) in modules.iter().enumerate() {
        if index > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{} ({:?})", module.module_id, module.name)?;
    }
    Ok(())
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(error) => Some(error),
            Self::HttpClient(source) | Self::Transport { source, .. } => Some(source),
            Self::Decode { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<ConfigError> for Error {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}
