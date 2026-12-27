//! Relay's application core.
//!
//! Everything a front end needs (desktop, CLI, MCP server) without any of
//! them: prepare a request against its scopes, run it, remember it. Nothing
//! here depends on GPUI, and nothing blocks the caller's thread: executions
//! run on the core's own Tokio runtime and report through a channel.

mod auth;
mod engine;
pub mod fuzzy;
mod history;
mod import;
pub mod json;
mod prepare;
pub mod search;
mod settings;

pub use auth::providers;
pub use engine::{ExecutionEvent, ExecutionHandle, Relay, RunInfo, state_of};
pub use import::{ImportOutcome, apply_import};
pub use prepare::{Prepared, RequestScope, layers_for, prepare};
pub use settings::{RecentWorkspace, Settings};

pub use relay_domain as domain;
pub use relay_exporters as exporters;
pub use relay_importers as importers;
pub use relay_storage::Storage;
pub use relay_variables as variables;
pub use relay_workspace as workspace;

/// Version shown in the interface.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
