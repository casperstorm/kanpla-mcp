//! The Kanpla backend: Firebase authentication plus the internal endpoints
//! the web app uses to load menus and orders.
//!
//! Everything here is read-only by construction. [`Client`] exposes no generic
//! request method, only the queries below, so adding a capability means adding
//! a method in `client.rs` where it can be reviewed.

mod auth;
mod client;
mod http;
pub mod wire;

pub use client::{Client, Module, ModuleMenu};
