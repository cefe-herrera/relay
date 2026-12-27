use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Auth, RequestDefinition, Variable, WorkspaceId};

/// The current on-disk format. Bumped with a migration when files change shape.
pub const FORMAT_VERSION: u32 = 1;

/// `workspace.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub format_version: u32,
    pub id: WorkspaceId,
    pub name: String,
    #[serde(default, skip_serializing_if = "is_inherit")]
    pub auth: Auth,
    #[serde(default)]
    pub variables: Vec<Variable>,
}

fn is_inherit(auth: &Auth) -> bool {
    matches!(auth, Auth::Inherit)
}

/// `folder.toml` inside a collection or folder directory. Optional: a folder
/// without one is named after its directory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_inherit")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Variable>,
    /// Entry file and directory names in display order. Entries not listed
    /// follow, sorted by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

impl FolderConfig {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `environments/<name>.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    /// The file stem; also the display name.
    #[serde(skip)]
    pub name: String,
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Names of the secrets this environment expects. Values live in the
    /// operating system's credential store.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// Marks environments where a mistake is costly; Relay asks before running
    /// automation against them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
}

/// A request and where it lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestEntry {
    pub definition: RequestDefinition,
    /// Path relative to the workspace's `.relay` directory, `/`-separated.
    pub file: String,
    /// Position inside the file (a `.http` file may hold several requests).
    pub index: usize,
    /// `@name = value` lines above the first request of the file; they apply
    /// to every request in it, below the request's own variables.
    pub file_variables: Vec<Variable>,
    /// Hash of the file's bytes when it was read, to detect outside edits.
    pub file_hash: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// Path relative to `.relay`, `/`-separated.
    pub path: String,
    pub name: String,
    pub config: FolderConfig,
    pub folders: Vec<Folder>,
    pub requests: Vec<RequestEntry>,
}

/// A top-level folder under `collections/`.
pub type Collection = Folder;

impl Folder {
    /// Depth-first walk over every request below this folder.
    pub fn walk_requests<'a>(&'a self, visit: &mut dyn FnMut(&'a RequestEntry, &[&'a Folder])) {
        fn go<'a>(
            folder: &'a Folder,
            trail: &mut Vec<&'a Folder>,
            visit: &mut dyn FnMut(&'a RequestEntry, &[&'a Folder]),
        ) {
            trail.push(folder);
            for request in &folder.requests {
                visit(request, trail);
            }
            for child in &folder.folders {
                go(child, trail, visit);
            }
            trail.pop();
        }
        go(self, &mut Vec::new(), visit);
    }

    pub fn request_count(&self) -> usize {
        self.requests.len() + self.folders.iter().map(Folder::request_count).sum::<usize>()
    }
}

/// A loaded workspace: the files under `<root>/.relay`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The project directory that contains `.relay`.
    pub root: PathBuf,
    pub config: WorkspaceConfig,
    /// The `collections/` directory: its folders are the collections, its
    /// requests are loose files at the top.
    pub tree: Folder,
    pub environments: Vec<Environment>,
    /// Files Relay could not read, with the reason. They are shown, never
    /// overwritten.
    pub problems: Vec<(String, String)>,
}

impl Workspace {
    pub fn collections(&self) -> &[Collection] {
        &self.tree.folders
    }

    /// The folder at `path` (relative to `.relay`).
    pub fn folder(&self, path: &str) -> Option<&Folder> {
        fn go<'a>(folder: &'a Folder, path: &str) -> Option<&'a Folder> {
            if folder.path == path {
                return Some(folder);
            }
            folder.folders.iter().find_map(|child| go(child, path))
        }
        go(&self.tree, path)
    }

    pub fn environment(&self, name: &str) -> Option<&Environment> {
        self.environments.iter().find(|env| env.name == name)
    }

    /// The request with this id and the folders that contain it, outermost first.
    pub fn find_request(&self, id: crate::RequestId) -> Option<(&RequestEntry, Vec<&Folder>)> {
        let mut found = None;
        self.tree.walk_requests(&mut |entry, trail| {
            if found.is_none() && entry.definition.id == id {
                // The root `collections/` folder is not a scope of its own.
                found = Some((entry, trail[1..].to_vec()));
            }
        });
        found
    }

    pub fn request_count(&self) -> usize {
        self.tree.request_count()
    }
}
