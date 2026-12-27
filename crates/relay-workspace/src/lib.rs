//! Git-native workspace storage: `.http` request files and TOML configuration
//! under `<project>/.relay`.
//!
//! Files are the source of truth. Serialization is deterministic, writes are
//! atomic, and a request is only written if reading it back gives the same
//! request.

mod fs_repository;
pub mod http_file;
mod toml_files;
mod watcher;

pub use fs_repository::{FsWorkspace, content_hash, slugify};
pub use http_file::{HttpFile, ParseProblem, normalize, parse, serialize};
pub use watcher::{WorkspaceWatcher, watch};

/// Directory inside a project that holds the workspace.
pub const RELAY_DIR: &str = ".relay";
pub const COLLECTIONS_DIR: &str = "collections";
pub const ENVIRONMENTS_DIR: &str = "environments";
pub const WORKSPACE_FILE: &str = "workspace.toml";
pub const FOLDER_FILE: &str = "folder.toml";
