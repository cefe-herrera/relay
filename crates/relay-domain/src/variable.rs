use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl Variable {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into(), enabled: true }
    }
}

/// Where a variable comes from. Ordered from highest to lowest priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VariableScope {
    Request,
    Execution,
    Folder,
    Collection,
    Environment,
    Workspace,
    Global,
}

impl VariableScope {
    pub fn label(self) -> &'static str {
        match self {
            VariableScope::Request => "Request",
            VariableScope::Execution => "Execution",
            VariableScope::Folder => "Folder",
            VariableScope::Collection => "Collection",
            VariableScope::Environment => "Environment",
            VariableScope::Workspace => "Workspace",
            VariableScope::Global => "Global",
        }
    }
}

/// The variables one scope contributes to a resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableLayer {
    pub scope: VariableScope,
    /// What the user sees as the origin: `staging`, `auth/`, ...
    pub source: String,
    pub variables: Vec<Variable>,
}

impl VariableLayer {
    pub fn new(scope: VariableScope, source: impl Into<String>, variables: Vec<Variable>) -> Self {
        Self { scope, source: source.into(), variables }
    }
}

/// Names a secret kept in the operating system's credential store. The value
/// never appears in a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SecretReference {
    /// Secrets are isolated per workspace.
    pub workspace: crate::WorkspaceId,
    /// Environment-specific secrets shadow workspace-wide ones.
    pub environment: Option<String>,
    pub name: String,
}
