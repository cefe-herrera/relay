//! Relay's domain model: the entities and ports every other crate builds on.
//!
//! This crate knows nothing about GPUI, SQLite, Reqwest or Tokio. Adapters
//! implement the traits in [`ports`]; the application layer wires them.

pub mod auth;
pub mod cancel;
pub mod error;
pub mod execution;
pub mod history;
pub mod ids;
pub mod ports;
pub mod query;
pub mod request;
pub mod variable;
pub mod workspace;

pub use auth::{ApiKeyPlacement, Auth};
pub use cancel::CancelToken;
pub use error::{DomainError, ExecutionError, ExecutionErrorKind};
pub use execution::{
    Cookie, ExecutionContext, ExecutionLimits, ExecutionMetrics, ExecutionState, ProgressFn,
    RedirectHop, ResolvedBody, ResolvedPart, ResolvedPartValue, ResolvedRequest, Response,
    ResponseBody, TimelineEvent,
};
pub use history::{HistoryEntry, HistoryFilter};
pub use ids::{CollectionId, ExecutionId, HistoryId, RequestId, WorkspaceId};
pub use request::{
    Body, KeyValue, Method, MultipartField, MultipartValue, RawKind, RequestDefinition,
    RequestSettings,
};
pub use variable::{SecretReference, Variable, VariableLayer, VariableScope};
pub use workspace::{
    Collection, Environment, Folder, FolderConfig, RequestEntry, Workspace, WorkspaceConfig,
};
