use serde::{Deserialize, Serialize};

use crate::{
    ExecutionMetrics, ExecutionState, HistoryId, RequestDefinition, RequestId, WorkspaceId,
};

/// One finished execution as the history remembers it. Secrets are redacted
/// before an entry is built.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: HistoryId,
    pub workspace: Option<WorkspaceId>,
    pub request: Option<RequestId>,
    pub name: String,
    pub method: String,
    /// The resolved URL, redacted.
    pub url: String,
    pub environment: Option<String>,
    pub state: ExecutionState,
    pub status: Option<u16>,
    pub error: Option<String>,
    pub metrics: ExecutionMetrics,
    /// The request as it was written (templates unresolved), to reopen it.
    pub definition: RequestDefinition,
    pub response_headers: Vec<(String, String)>,
    /// The start of the response body, redacted; `None` for binary bodies.
    pub response_preview: Option<String>,
    pub response_truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    pub workspace: Option<WorkspaceId>,
    pub request: Option<RequestId>,
    /// Matches name, method or URL, case-insensitively.
    pub search: String,
    pub limit: u32,
    pub offset: u32,
}
