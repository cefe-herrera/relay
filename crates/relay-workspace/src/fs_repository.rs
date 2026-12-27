use std::io::Write;
use std::path::{Component, Path, PathBuf};

use relay_domain::ports::{
    ImportedCollection, RepositoryError, RequestRepository, WorkspaceRepository,
};
use relay_domain::workspace::FORMAT_VERSION;
use relay_domain::{
    Environment, Folder, FolderConfig, RequestDefinition, RequestEntry, RequestId, Workspace,
    WorkspaceConfig, WorkspaceId,
};

use crate::http_file::{self, HttpFile};
use crate::{
    COLLECTIONS_DIR, ENVIRONMENTS_DIR, FOLDER_FILE, RELAY_DIR, WORKSPACE_FILE, toml_files,
};

/// FNV-1a over a file's bytes: cheap change detection, not security.
pub fn content_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

/// A file or directory name for a display name: lowercase, `-` separated.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() { "untitled".into() } else { slug }
}

fn io_error(path: &Path, error: std::io::Error) -> RepositoryError {
    RepositoryError::Io { path: path.display().to_string(), message: error.to_string() }
}

fn format_error(path: &str, message: impl Into<String>) -> RepositoryError {
    RepositoryError::Format { path: path.to_string(), message: message.into() }
}

/// The workspace stored as plain files under `<root>/.relay`.
#[derive(Clone, Copy, Debug, Default)]
pub struct FsWorkspace;

impl FsWorkspace {
    pub fn relay_dir(root: &Path) -> PathBuf {
        root.join(RELAY_DIR)
    }

    pub fn is_workspace(root: &Path) -> bool {
        Self::relay_dir(root).join(WORKSPACE_FILE).is_file()
    }

    /// Resolves a `/`-separated path relative to `.relay`, refusing anything
    /// that would leave it.
    pub fn resolve(root: &Path, relative: &str) -> Result<PathBuf, RepositoryError> {
        let relative_path = Path::new(relative);
        let safe = !relative.is_empty()
            && relative_path.components().all(|c| matches!(c, Component::Normal(_)));
        if !safe {
            return Err(RepositoryError::Invalid(format!(
                "`{relative}` is not a path inside the workspace"
            )));
        }
        Ok(Self::relay_dir(root).join(relative_path))
    }

    /// Writes through a temporary file in the same directory and renames it
    /// into place, so readers never see a half-written file.
    fn write_atomic(path: &Path, contents: &str) -> Result<u64, RepositoryError> {
        let directory = path.parent().ok_or_else(|| {
            RepositoryError::Invalid(format!("{} has no parent directory", path.display()))
        })?;
        std::fs::create_dir_all(directory).map_err(|e| io_error(directory, e))?;
        let mut temporary = tempfile::Builder::new()
            .prefix(".relay-tmp-")
            .tempfile_in(directory)
            .map_err(|e| io_error(directory, e))?;
        temporary.write_all(contents.as_bytes()).map_err(|e| io_error(path, e))?;
        temporary.as_file().sync_all().map_err(|e| io_error(path, e))?;
        temporary.persist(path).map_err(|e| io_error(path, e.error))?;
        Ok(content_hash(contents.as_bytes()))
    }

    /// The hash of a workspace file as it is on disk now, if it exists.
    pub fn file_hash(root: &Path, file: &str) -> Option<u64> {
        let path = Self::resolve(root, file).ok()?;
        std::fs::read(path).ok().map(|bytes| content_hash(&bytes))
    }

    /// A file name under `folder` that is not taken yet, for `name`.
    pub fn unique_path(root: &Path, folder: &str, name: &str, extension: &str) -> String {
        let slug = slugify(name);
        let mut candidate = format!("{folder}/{slug}{extension}");
        let mut counter = 2;
        while Self::resolve(root, &candidate).is_ok_and(|p| p.exists()) {
            candidate = format!("{folder}/{slug}-{counter}{extension}");
            counter += 1;
        }
        candidate
    }

    /// Creates a new single-request file in `folder` and returns its path and hash.
    pub fn create_request(
        &self,
        root: &Path,
        folder: &str,
        request: &RequestDefinition,
    ) -> Result<(String, u64), RepositoryError> {
        let file = Self::unique_path(root, folder, &request.name, ".http");
        let hash = self.save_request(root, &file, 0, request, None, false)?;
        Ok((file, hash))
    }

    /// Writes an imported collection under `parent`, never overwriting:
    /// names that exist get a numeric suffix. Returns the folder created.
    pub fn write_import(
        &self,
        root: &Path,
        parent: &str,
        collection: &ImportedCollection,
    ) -> Result<String, RepositoryError> {
        let folder = Self::unique_path(root, parent, &collection.name, "");
        let directory = Self::resolve(root, &folder)?;
        std::fs::create_dir_all(&directory).map_err(|e| io_error(&directory, e))?;
        let config = FolderConfig {
            name: Some(collection.name.clone()).filter(|n| slugify(n) != *n),
            auth: collection.auth.clone(),
            variables: collection.variables.clone(),
            order: Vec::new(),
        };
        if !config.is_empty() {
            self.save_folder_config(root, &folder, &config)?;
        }
        for request in &collection.requests {
            // Imported ids may repeat across imports; every file gets its own.
            let mut request = request.clone();
            request.id = RequestId::new();
            self.create_request(root, &folder, &request)?;
        }
        for child in &collection.folders {
            self.write_import(root, &folder, child)?;
        }
        Ok(folder)
    }

    /// Moves a file or folder into `target_folder`, keeping its name.
    pub fn move_into(
        &self,
        root: &Path,
        from: &str,
        target_folder: &str,
    ) -> Result<String, RepositoryError> {
        let name = from.rsplit('/').next().unwrap_or(from);
        let to = format!("{target_folder}/{name}");
        if to == from {
            return Ok(to);
        }
        if target_folder == from || target_folder.starts_with(&format!("{from}/")) {
            return Err(RepositoryError::Invalid("a folder cannot be moved into itself".into()));
        }
        self.rename(root, from, &to)?;
        Ok(to)
    }

    fn read_http(
        path: &Path,
        relative: &str,
    ) -> Result<(HttpFile, Vec<String>, u64), RepositoryError> {
        let bytes = std::fs::read(path).map_err(|e| io_error(path, e))?;
        let hash = content_hash(&bytes);
        let source = String::from_utf8(bytes)
            .map_err(|_| format_error(relative, "the file is not valid UTF-8"))?;
        let (file, problems) = http_file::parse(&source, relative);
        let problems =
            problems.into_iter().map(|p| format!("line {}: {}", p.line, p.message)).collect();
        Ok((file, problems, hash))
    }

    fn load_folder(
        directory: &Path,
        relative: &str,
        problems: &mut Vec<(String, String)>,
    ) -> Folder {
        let mut config = FolderConfig::default();
        let config_path = directory.join(FOLDER_FILE);
        if config_path.is_file() {
            match std::fs::read_to_string(&config_path)
                .map_err(|e| e.to_string())
                .and_then(|source| toml_files::parse_folder(&source))
            {
                Ok(parsed) => config = parsed,
                Err(message) => problems.push((format!("{relative}/{FOLDER_FILE}"), message)),
            }
        }

        let mut names: Vec<(String, bool)> = match std::fs::read_dir(directory) {
            Ok(entries) => entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_str()?.to_string();
                    let is_dir = entry.file_type().ok()?.is_dir();
                    (!name.starts_with('.')).then_some((name, is_dir))
                })
                .collect(),
            Err(error) => {
                problems.push((relative.to_string(), error.to_string()));
                Vec::new()
            }
        };
        // Listed entries first, in the listed order; the rest by name.
        names.sort_by(|a, b| {
            let rank =
                |name: &str| config.order.iter().position(|o| o == name).unwrap_or(usize::MAX);
            rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });

        let mut folder = Folder {
            path: relative.to_string(),
            name: config
                .name
                .clone()
                .unwrap_or_else(|| relative.rsplit('/').next().unwrap_or(relative).to_string()),
            config,
            folders: Vec::new(),
            requests: Vec::new(),
        };
        for (name, is_dir) in names {
            let child_relative = format!("{relative}/{name}");
            let child_path = directory.join(&name);
            if is_dir {
                folder.folders.push(Self::load_folder(&child_path, &child_relative, problems));
                continue;
            }
            let is_request = Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("http") || e.eq_ignore_ascii_case("rest"));
            if !is_request {
                continue;
            }
            match Self::read_http(&child_path, &child_relative) {
                Ok((file, file_problems, hash)) => {
                    for message in file_problems {
                        problems.push((child_relative.clone(), message));
                    }
                    for (index, definition) in file.requests.into_iter().enumerate() {
                        folder.requests.push(RequestEntry {
                            definition,
                            file: child_relative.clone(),
                            index,
                            file_variables: file.variables.clone(),
                            file_hash: hash,
                        });
                    }
                }
                Err(error) => problems.push((child_relative, error.to_string())),
            }
        }
        folder
    }
}

/// Why a request would not survive being written and read back, if it would not.
fn round_trip_problem(request: &RequestDefinition) -> Option<String> {
    let expected = http_file::normalize(request);
    let text =
        http_file::serialize(&HttpFile { requests: vec![request.clone()], ..Default::default() });
    let (file, problems) = http_file::parse(&text, "check.http");
    if let Some(problem) = problems.first() {
        return Some(problem.message.clone());
    }
    let actual = match file.requests.as_slice() {
        [single] => single,
        _ => return Some("the body contains a `###` line, which separates requests".into()),
    };
    if *actual == expected {
        return None;
    }
    let field = if actual.url != expected.url || actual.method != expected.method {
        "the request line"
    } else if actual.headers != expected.headers {
        "a header (names cannot contain `:` and values cannot span lines)"
    } else if actual.body != expected.body {
        "the body"
    } else if actual.variables != expected.variables {
        "a variable"
    } else if actual.params != expected.params {
        "a query parameter"
    } else {
        "a field"
    };
    Some(format!("{field} cannot be represented in the .http format"))
}

impl WorkspaceRepository for FsWorkspace {
    fn create(&self, root: &Path, name: &str) -> Result<Workspace, RepositoryError> {
        let relay = Self::relay_dir(root);
        if relay.join(WORKSPACE_FILE).exists() {
            return Err(RepositoryError::AlreadyExists(format!(
                "a workspace in {}",
                root.display()
            )));
        }
        for directory in [COLLECTIONS_DIR, ENVIRONMENTS_DIR] {
            let path = relay.join(directory);
            std::fs::create_dir_all(&path).map_err(|e| io_error(&path, e))?;
        }
        let config = WorkspaceConfig {
            format_version: FORMAT_VERSION,
            id: WorkspaceId::new(),
            name: name.trim().to_string(),
            auth: relay_domain::Auth::Inherit,
            variables: Vec::new(),
        };
        self.save_config(root, &config)?;
        self.load(root)
    }

    fn load(&self, root: &Path) -> Result<Workspace, RepositoryError> {
        let relay = Self::relay_dir(root);
        let config_path = relay.join(WORKSPACE_FILE);
        if !config_path.is_file() {
            return Err(RepositoryError::NotFound(format!(
                "a Relay workspace in {} (no {RELAY_DIR}/{WORKSPACE_FILE})",
                root.display()
            )));
        }
        let source =
            std::fs::read_to_string(&config_path).map_err(|e| io_error(&config_path, e))?;
        let config = toml_files::parse_workspace(&source)
            .map_err(|message| format_error(WORKSPACE_FILE, message))?;

        let mut problems = Vec::new();
        let mut environments = Vec::new();
        let environments_dir = relay.join(ENVIRONMENTS_DIR);
        if let Ok(entries) = std::fs::read_dir(&environments_dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
                .collect();
            files.sort();
            for path in files {
                let Some(name) = path.file_stem().and_then(|s| s.to_str()) else { continue };
                match std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|source| toml_files::parse_environment(name, &source))
                {
                    Ok(environment) => environments.push(environment),
                    Err(message) => {
                        problems.push((format!("{ENVIRONMENTS_DIR}/{name}.toml"), message))
                    }
                }
            }
        }

        let collections_dir = relay.join(COLLECTIONS_DIR);
        let tree = if collections_dir.is_dir() {
            Self::load_folder(&collections_dir, COLLECTIONS_DIR, &mut problems)
        } else {
            Folder {
                path: COLLECTIONS_DIR.into(),
                name: COLLECTIONS_DIR.into(),
                ..Default::default()
            }
        };
        Ok(Workspace { root: root.to_path_buf(), config, tree, environments, problems })
    }

    fn save_config(&self, root: &Path, config: &WorkspaceConfig) -> Result<(), RepositoryError> {
        let text = toml_files::write_workspace(config)
            .map_err(|message| format_error(WORKSPACE_FILE, message))?;
        Self::write_atomic(&Self::relay_dir(root).join(WORKSPACE_FILE), &text).map(|_| ())
    }

    fn save_environment(
        &self,
        root: &Path,
        environment: &Environment,
    ) -> Result<(), RepositoryError> {
        let name = environment.name.trim();
        let valid = !name.is_empty()
            && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '));
        if !valid {
            return Err(RepositoryError::Invalid(format!(
                "`{name}` is not a valid environment name: use letters, digits, spaces, `-`, `_` and `.`"
            )));
        }
        let relative = format!("{ENVIRONMENTS_DIR}/{name}.toml");
        let text = toml_files::write_environment(environment)
            .map_err(|message| format_error(&relative, message))?;
        Self::write_atomic(&Self::resolve(root, &relative)?, &text).map(|_| ())
    }

    fn delete_environment(&self, root: &Path, name: &str) -> Result<(), RepositoryError> {
        let path = Self::resolve(root, &format!("{ENVIRONMENTS_DIR}/{name}.toml"))?;
        std::fs::remove_file(&path).map_err(|e| io_error(&path, e))
    }

    fn save_folder_config(
        &self,
        root: &Path,
        folder: &str,
        config: &FolderConfig,
    ) -> Result<(), RepositoryError> {
        let relative = format!("{folder}/{FOLDER_FILE}");
        let path = Self::resolve(root, &relative)?;
        if config.is_empty() {
            return match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(io_error(&path, error)),
            };
        }
        let text =
            toml_files::write_folder(config).map_err(|message| format_error(&relative, message))?;
        Self::write_atomic(&path, &text).map(|_| ())
    }
}

impl RequestRepository for FsWorkspace {
    fn save_request(
        &self,
        root: &Path,
        file: &str,
        index: usize,
        request: &RequestDefinition,
        expected: Option<u64>,
        force: bool,
    ) -> Result<u64, RepositoryError> {
        let path = Self::resolve(root, file)?;
        if let Some(problem) = round_trip_problem(request) {
            return Err(RepositoryError::Invalid(format!(
                "`{}` was not saved: {problem}.",
                request.name
            )));
        }
        let mut contents = HttpFile::default();
        if path.exists() {
            let (existing, problems, hash) = Self::read_http(&path, file)?;
            if !force && expected.is_some_and(|seen| seen != hash) {
                return Err(RepositoryError::Conflict { path: file.to_string() });
            }
            if !force && !problems.is_empty() {
                return Err(RepositoryError::Invalid(format!(
                    "{file} has content Relay could not read ({}); saving would drop it. Fix the file or overwrite it.",
                    problems.join("; ")
                )));
            }
            contents = existing;
        }
        if index < contents.requests.len() {
            contents.requests[index] = request.clone();
        } else {
            contents.requests.push(request.clone());
        }
        Self::write_atomic(&path, &http_file::serialize(&contents))
    }

    fn delete_request(&self, root: &Path, file: &str, index: usize) -> Result<(), RepositoryError> {
        let path = Self::resolve(root, file)?;
        let (mut contents, _, _) = Self::read_http(&path, file)?;
        if index >= contents.requests.len() {
            return Err(RepositoryError::NotFound(format!("request {index} in {file}")));
        }
        contents.requests.remove(index);
        if contents.requests.is_empty() {
            std::fs::remove_file(&path).map_err(|e| io_error(&path, e))
        } else {
            Self::write_atomic(&path, &http_file::serialize(&contents)).map(|_| ())
        }
    }

    fn create_folder(&self, root: &Path, path: &str) -> Result<(), RepositoryError> {
        let directory = Self::resolve(root, path)?;
        if directory.exists() {
            return Err(RepositoryError::AlreadyExists(path.to_string()));
        }
        std::fs::create_dir_all(&directory).map_err(|e| io_error(&directory, e))
    }

    fn rename(&self, root: &Path, from: &str, to: &str) -> Result<(), RepositoryError> {
        let source = Self::resolve(root, from)?;
        let target = Self::resolve(root, to)?;
        if !source.exists() {
            return Err(RepositoryError::NotFound(from.to_string()));
        }
        // On case-insensitive file systems a case-only rename "exists" already.
        let same = from.eq_ignore_ascii_case(to);
        if target.exists() && !same {
            return Err(RepositoryError::AlreadyExists(to.to_string()));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        }
        std::fs::rename(&source, &target).map_err(|e| io_error(&source, e))
    }

    fn delete_folder(&self, root: &Path, path: &str) -> Result<(), RepositoryError> {
        if path == COLLECTIONS_DIR {
            return Err(RepositoryError::Invalid(
                "the collections directory cannot be deleted".into(),
            ));
        }
        let directory = Self::resolve(root, path)?;
        std::fs::remove_dir_all(&directory).map_err(|e| io_error(&directory, e))
    }
}

#[cfg(test)]
mod tests {
    use relay_domain::{Auth, Body, KeyValue, Method, RawKind, Variable};

    use super::*;

    fn workspace() -> (tempfile::TempDir, Workspace) {
        let directory = tempfile::tempdir().expect("temp dir");
        let workspace = FsWorkspace.create(directory.path(), "Shop API").expect("created");
        (directory, workspace)
    }

    fn request(name: &str) -> RequestDefinition {
        let mut request = RequestDefinition::new(name);
        request.set_url("{{base_url}}/customers?page=1");
        request.headers = vec![KeyValue::new("Accept", "application/json")];
        request
    }

    #[test]
    fn a_created_workspace_loads_empty() {
        let (directory, workspace) = workspace();
        assert_eq!(workspace.config.name, "Shop API");
        assert_eq!(workspace.request_count(), 0);
        assert!(FsWorkspace::is_workspace(directory.path()));
        assert!(matches!(
            FsWorkspace.create(directory.path(), "again"),
            Err(RepositoryError::AlreadyExists(_))
        ));
        let empty = tempfile::tempdir().expect("temp dir");
        assert!(matches!(FsWorkspace.load(empty.path()), Err(RepositoryError::NotFound(_))));
    }

    #[test]
    fn requests_persist_as_http_files_in_nested_folders() {
        let (directory, _) = workspace();
        let root = directory.path();
        FsWorkspace.create_folder(root, "collections/customers").expect("folder");
        FsWorkspace.create_folder(root, "collections/customers/admin").expect("folder");
        let (file, _) = FsWorkspace
            .create_request(root, "collections/customers", &request("Find all"))
            .expect("saved");
        assert_eq!(file, "collections/customers/find-all.http");
        let (second, _) = FsWorkspace
            .create_request(root, "collections/customers", &request("Find all"))
            .expect("saved");
        assert_eq!(second, "collections/customers/find-all-2.http");
        FsWorkspace
            .create_request(root, "collections/customers/admin", &request("Purge"))
            .expect("saved");

        let text = std::fs::read_to_string(root.join(".relay/collections/customers/find-all.http"))
            .expect("file");
        assert!(text.starts_with("### Find all\n# @id "), "{text}");
        assert!(text.contains("GET {{base_url}}/customers?page=1\nAccept: application/json\n"));

        let workspace = FsWorkspace.load(root).expect("loads");
        assert!(workspace.problems.is_empty(), "{:?}", workspace.problems);
        assert_eq!(workspace.request_count(), 3);
        let customers = &workspace.collections()[0];
        assert_eq!(customers.name, "customers");
        assert_eq!(customers.folders[0].requests[0].definition.name, "Purge");
        let id = customers.requests.iter().find(|r| r.file == file).expect("listed").definition.id;
        let (entry, trail) = workspace.find_request(id).expect("found");
        assert_eq!(entry.file, file);
        assert_eq!(trail.len(), 1);
    }

    #[test]
    fn saving_detects_outside_edits_and_can_overwrite() {
        let (directory, _) = workspace();
        let root = directory.path();
        let mut definition = request("Edit me");
        let (file, hash) =
            FsWorkspace.create_request(root, "collections", &definition).expect("saved");

        // Someone edits the file outside Relay.
        let path = root.join(".relay").join(&file);
        let mut text = std::fs::read_to_string(&path).expect("file");
        text.push_str("X-Outside: 1\n");
        std::fs::write(&path, text).expect("write");

        definition.method = Method::post();
        let conflict = FsWorkspace.save_request(root, &file, 0, &definition, Some(hash), false);
        assert!(matches!(conflict, Err(RepositoryError::Conflict { .. })));
        assert!(std::fs::read_to_string(&path).expect("file").contains("X-Outside"));

        let new_hash = FsWorkspace
            .save_request(root, &file, 0, &definition, Some(hash), true)
            .expect("forced");
        assert_eq!(FsWorkspace::file_hash(root, &file), Some(new_hash));
        assert!(std::fs::read_to_string(&path).expect("file").contains("POST {{base_url}}"));
    }

    #[test]
    fn saving_one_request_keeps_the_others_in_the_file() {
        let (directory, _) = workspace();
        let root = directory.path();
        let path = root.join(".relay/collections/both.http");
        std::fs::write(&path, "# shared notes\n@host = a.test\n\n### One\nGET http://{{host}}/1\n\n### Two\nGET http://{{host}}/2\n")
            .expect("write");
        let workspace = FsWorkspace.load(root).expect("loads");
        let mut two = workspace.tree.requests[1].clone();
        assert_eq!(two.file_variables, vec![Variable::new("host", "a.test")]);
        two.definition.body = Body::Raw { kind: RawKind::Json, content: "{}".into() };
        two.definition.method = Method::post();
        FsWorkspace
            .save_request(root, &two.file, two.index, &two.definition, Some(two.file_hash), false)
            .expect("saved");
        let text = std::fs::read_to_string(&path).expect("file");
        assert!(text.starts_with("# shared notes\n@host = a.test\n\n### One\n"), "{text}");
        assert!(text.contains("### Two\n"));
        assert!(text.contains("POST http://{{host}}/2\n\n{}\n"));

        FsWorkspace.delete_request(root, "collections/both.http", 0).expect("deleted");
        assert_eq!(FsWorkspace.load(root).expect("loads").request_count(), 1);
        FsWorkspace.delete_request(root, "collections/both.http", 0).expect("deleted");
        assert!(!path.exists());
    }

    #[test]
    fn a_request_that_would_not_round_trip_is_refused_and_nothing_is_written() {
        let (directory, _) = workspace();
        let root = directory.path();
        let mut definition = request("Tricky");
        definition.body = Body::Raw { kind: RawKind::Text, content: "one\n### two\nthree".into() };
        let result = FsWorkspace.create_request(root, "collections", &definition);
        assert!(matches!(result, Err(RepositoryError::Invalid(_))), "{result:?}");
        assert!(!root.join(".relay/collections/tricky.http").exists());
    }

    #[test]
    fn unreadable_files_are_reported_and_protected() {
        let (directory, _) = workspace();
        let root = directory.path();
        let path = root.join(".relay/collections/odd.http");
        std::fs::write(&path, "### Odd\nGET https://a.test\nthis is not a header\n")
            .expect("write");
        let workspace = FsWorkspace.load(root).expect("loads");
        assert_eq!(workspace.problems.len(), 1);
        let entry = workspace.tree.requests[0].clone();
        let refused =
            FsWorkspace.save_request(root, &entry.file, 0, &entry.definition, None, false);
        assert!(matches!(refused, Err(RepositoryError::Invalid(_))));
        assert!(std::fs::read_to_string(&path).expect("file").contains("this is not a header"));

        std::fs::write(root.join(".relay/collections/bin.http"), [0xff, 0xfe, 0x00])
            .expect("write");
        let workspace = FsWorkspace.load(root).expect("loads");
        assert!(
            workspace
                .problems
                .iter()
                .any(|(file, message)| file.ends_with("bin.http") && message.contains("UTF-8"))
        );
    }

    #[test]
    fn environments_and_folder_settings_persist() {
        let (directory, mut workspace) = workspace();
        let root = directory.path();
        let environment = Environment {
            name: "staging".into(),
            variables: vec![Variable::new("base_url", "https://staging.test")],
            secrets: vec!["password".into()],
            protected: false,
        };
        FsWorkspace.save_environment(root, &environment).expect("saved");
        assert!(
            FsWorkspace
                .save_environment(root, &Environment { name: "../x".into(), ..environment.clone() })
                .is_err()
        );

        FsWorkspace.create_folder(root, "collections/auth").expect("folder");
        FsWorkspace.create_request(root, "collections/auth", &request("Refresh")).expect("saved");
        FsWorkspace.create_request(root, "collections/auth", &request("Login")).expect("saved");
        let config = FolderConfig {
            name: Some("Authentication".into()),
            auth: Auth::Bearer { token: "{{token}}".into() },
            variables: vec![Variable::new("realm", "shop")],
            order: vec!["refresh.http".into(), "login.http".into()],
        };
        FsWorkspace.save_folder_config(root, "collections/auth", &config).expect("saved");

        workspace.config.variables = vec![Variable::new("tenant", "acme")];
        FsWorkspace.save_config(root, &workspace.config).expect("saved");

        let loaded = FsWorkspace.load(root).expect("loads");
        assert_eq!(loaded.environment("staging"), Some(&environment));
        assert_eq!(loaded.config.variables, workspace.config.variables);
        let auth = &loaded.collections()[0];
        assert_eq!(auth.name, "Authentication");
        assert_eq!(auth.config, config);
        let names: Vec<_> = auth.requests.iter().map(|r| r.definition.name.as_str()).collect();
        assert_eq!(names, vec!["Refresh", "Login"]);

        FsWorkspace.delete_environment(root, "staging").expect("deleted");
        FsWorkspace
            .save_folder_config(root, "collections/auth", &FolderConfig::default())
            .expect("cleared");
        assert!(!root.join(".relay/collections/auth/folder.toml").exists());
    }

    #[test]
    fn paths_cannot_leave_the_workspace() {
        let (directory, _) = workspace();
        let root = directory.path();
        for path in ["../outside", "collections/../../x", "/etc/passwd", "C:\\x", ""] {
            assert!(FsWorkspace::resolve(root, path).is_err(), "{path}");
        }
        assert!(FsWorkspace.rename(root, "collections", "../collections").is_err());
    }

    #[test]
    fn folders_and_files_move_and_rename() {
        let (directory, _) = workspace();
        let root = directory.path();
        FsWorkspace.create_folder(root, "collections/a").expect("folder");
        FsWorkspace.create_folder(root, "collections/b").expect("folder");
        let (file, _) =
            FsWorkspace.create_request(root, "collections/a", &request("One")).expect("saved");
        let moved = FsWorkspace.move_into(root, &file, "collections/b").expect("moved");
        assert_eq!(moved, "collections/b/one.http");
        assert!(FsWorkspace.move_into(root, "collections/b", "collections/b/inner").is_err());
        FsWorkspace.rename(root, "collections/b", "collections/c").expect("renamed");
        assert!(matches!(
            FsWorkspace.rename(root, "collections/a", "collections/c"),
            Err(RepositoryError::AlreadyExists(_))
        ));
        FsWorkspace.delete_folder(root, "collections/c").expect("deleted");
        assert!(FsWorkspace.delete_folder(root, "collections").is_err());
        assert_eq!(FsWorkspace.load(root).expect("loads").request_count(), 0);
    }

    #[test]
    fn imports_never_overwrite() {
        let (directory, _) = workspace();
        let root = directory.path();
        let collection = ImportedCollection {
            name: "Pet Store".into(),
            folders: vec![ImportedCollection {
                name: "pets".into(),
                requests: vec![request("List pets")],
                ..Default::default()
            }],
            requests: vec![request("Health")],
            variables: vec![Variable::new("base_url", "https://pets.test")],
            auth: Auth::Inherit,
        };
        let first = FsWorkspace.write_import(root, "collections", &collection).expect("imported");
        let second = FsWorkspace.write_import(root, "collections", &collection).expect("imported");
        assert_eq!(first, "collections/pet-store");
        assert_eq!(second, "collections/pet-store-2");
        let loaded = FsWorkspace.load(root).expect("loads");
        assert_eq!(loaded.request_count(), 4);
        assert_eq!(loaded.collections()[0].name, "Pet Store");
        assert_eq!(loaded.collections()[0].config.variables.len(), 1);
    }

    #[test]
    fn slugs_are_file_system_friendly() {
        assert_eq!(slugify("Get customers"), "get-customers");
        assert_eq!(slugify("  POST /v1/users?x=1 "), "post-v1-users-x-1");
        assert_eq!(slugify("Ñandú café"), "ñandú-café");
        assert_eq!(slugify("///"), "untitled");
    }
}
