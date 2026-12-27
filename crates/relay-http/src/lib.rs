//! The HTTP protocol handler: sends a [`ResolvedRequest`] with Reqwest on Tokio.
//!
//! The executor must be driven inside a Tokio runtime. It keeps one client
//! (and so one connection pool) per transport configuration and reuses it for
//! every execution.

mod body;
mod client;
mod cookies;
mod error;
mod executor;
mod redirect;

pub use executor::HttpExecutor;

/// Sent when the request names no `User-Agent`.
pub const USER_AGENT: &str = concat!("Relay/", env!("CARGO_PKG_VERSION"));

/// How much of a spilled body is kept in memory for display.
pub const SPILL_PREVIEW_BYTES: usize = 1024 * 1024;
