//! The ports adapters implement. Kept small: each exists because the
//! application depends on it from at least one place without knowing the
//! adapter.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use crate::{
    Auth, Environment, ExecutionContext, ExecutionError, FolderConfig, HistoryEntry, HistoryFilter,
    HistoryId, RequestDefinition, ResolvedRequest, Response, SecretReference, Workspace,
    WorkspaceConfig,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Sends a resolved request and returns its response.
pub trait RequestExecutor: Send + Sync {
    fn execute<'a>(
        &'a self,
        request: ResolvedRequest,
        context: ExecutionContext,
    ) -> BoxFuture<'a, Result<Response, ExecutionError>>;
}

/// A protocol the engine can speak, selected by URL scheme.
pub trait ProtocolHandler: RequestExecutor {
    fn schemes(&self) -> &'static [&'static str];
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the system credential store is not available: {0}")]
    Unavailable(String),
    #[error("the system credential store refused the operation: {0}")]
    Backend(String),
}

/// The operating system's credential store.
pub trait SecretStore: Send + Sync {
    fn get(&self, reference: &SecretReference) -> Result<Option<String>, SecretError>;
    fn set(&self, reference: &SecretReference, value: &str) -> Result<(), SecretError>;
    fn delete(&self, reference: &SecretReference) -> Result<(), SecretError>;
}

#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    #[error("{path}: {message}")]
    Format { path: String, message: String },
    #[error("{path} changed on disk since it was opened")]
    Conflict { path: String },
    #[error("{0} already exists")]
    AlreadyExists(String),
    #[error("{0} was not found")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("the history database failed: {0}")]
    Database(String),
}

/// Reads and writes a workspace's versionable files.
pub trait WorkspaceRepository: Send + Sync {
    fn create(&self, root: &Path, name: &str) -> Result<Workspace, RepositoryError>;
    fn load(&self, root: &Path) -> Result<Workspace, RepositoryError>;
    fn save_config(&self, root: &Path, config: &WorkspaceConfig) -> Result<(), RepositoryError>;
    fn save_environment(
        &self,
        root: &Path,
        environment: &Environment,
    ) -> Result<(), RepositoryError>;
    fn delete_environment(&self, root: &Path, name: &str) -> Result<(), RepositoryError>;
    fn save_folder_config(
        &self,
        root: &Path,
        folder: &str,
        config: &FolderConfig,
    ) -> Result<(), RepositoryError>;
}

/// Reads and writes requests inside a workspace.
pub trait RequestRepository: Send + Sync {
    /// Writes `request` at `file` (relative to `.relay`), position `index`.
    /// `expected` is the content hash seen when the file was read; a mismatch
    /// is a [`RepositoryError::Conflict`] unless `force` is set.
    fn save_request(
        &self,
        root: &Path,
        file: &str,
        index: usize,
        request: &RequestDefinition,
        expected: Option<u64>,
        force: bool,
    ) -> Result<u64, RepositoryError>;
    fn delete_request(&self, root: &Path, file: &str, index: usize) -> Result<(), RepositoryError>;
    fn create_folder(&self, root: &Path, path: &str) -> Result<(), RepositoryError>;
    fn rename(&self, root: &Path, from: &str, to: &str) -> Result<(), RepositoryError>;
    fn delete_folder(&self, root: &Path, path: &str) -> Result<(), RepositoryError>;
}

pub trait HistoryRepository: Send + Sync {
    fn record(&self, entry: &HistoryEntry) -> Result<(), RepositoryError>;
    fn list(&self, filter: &HistoryFilter) -> Result<Vec<HistoryEntry>, RepositoryError>;
    fn get(&self, id: HistoryId) -> Result<Option<HistoryEntry>, RepositoryError>;
    fn delete(&self, id: HistoryId) -> Result<(), RepositoryError>;
    fn clear(&self, workspace: Option<crate::WorkspaceId>) -> Result<(), RepositoryError>;
}

/// Turns one auth method into headers or query parameters.
pub trait AuthenticationProvider: Send + Sync {
    /// Whether this provider handles `auth`.
    fn supports(&self, auth: &Auth) -> bool;
    /// Applies resolved credentials to the outgoing request.
    fn apply(&self, auth: &Auth, request: &mut ResolvedRequest) -> Result<(), ExecutionError>;
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("this does not look like {format}: {reason}")]
    NotRecognized { format: &'static str, reason: String },
    #[error("{format} could not be read: {reason}")]
    Invalid { format: &'static str, reason: String },
}

/// The outcome of reading foreign data: nothing is written until the user
/// accepts the preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedCollection {
    pub name: String,
    pub folders: Vec<ImportedCollection>,
    pub requests: Vec<RequestDefinition>,
    pub variables: Vec<crate::Variable>,
    pub auth: Auth,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportPreview {
    pub collections: Vec<ImportedCollection>,
    pub environments: Vec<Environment>,
    /// Secret values found in the source as (environment, name, value). They
    /// go to the credential store on acceptance, never to a file.
    pub secrets: Vec<(String, String, String)>,
    /// Things that were dropped or changed, for the user to read.
    pub warnings: Vec<String>,
}

impl ImportedCollection {
    pub fn request_count(&self) -> usize {
        self.requests.len() + self.folders.iter().map(Self::request_count).sum::<usize>()
    }
}

impl ImportPreview {
    pub fn request_count(&self) -> usize {
        self.collections.iter().map(ImportedCollection::request_count).sum()
    }
}

pub trait RequestImporter: Send + Sync {
    fn format(&self) -> &'static str;
    /// A cheap check used to pick an importer for pasted or dropped content.
    fn detect(&self, content: &str) -> bool;
    fn import(&self, content: &str) -> Result<ImportPreview, ImportError>;
}

/// Renders a request as text in another tool's or language's terms.
pub trait RequestExporter: Send + Sync {
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    /// Syntax name for highlighting the output.
    fn language(&self) -> &'static str;
    fn export(&self, request: &ResolvedRequest) -> String;
}
