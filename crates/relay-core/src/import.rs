use std::path::Path;

use relay_domain::SecretReference;
use relay_domain::ports::{ImportPreview, RepositoryError, SecretStore, WorkspaceRepository};
use relay_domain::{Workspace, WorkspaceId};
use relay_workspace::{COLLECTIONS_DIR, FsWorkspace};

/// What an accepted import wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    /// Folders created, relative to `.relay`.
    pub folders: Vec<String>,
    pub environments: Vec<String>,
    pub secrets_stored: usize,
    pub notes: Vec<String>,
}

/// Writes an accepted import into the workspace. Nothing existing is
/// overwritten: colliding collections and environments get a numeric suffix.
pub fn apply_import(
    root: &Path,
    workspace: &Workspace,
    preview: &ImportPreview,
    secrets: &dyn SecretStore,
) -> Result<ImportOutcome, RepositoryError> {
    let repository = FsWorkspace;
    let mut outcome = ImportOutcome::default();
    for collection in &preview.collections {
        outcome.folders.push(repository.write_import(root, COLLECTIONS_DIR, collection)?);
    }
    for environment in &preview.environments {
        let mut environment = environment.clone();
        let original = environment.name.clone();
        let mut counter = 2;
        while workspace.environment(&environment.name).is_some()
            || outcome.environments.contains(&environment.name)
        {
            environment.name = format!("{original}-{counter}");
            counter += 1;
        }
        if environment.name != original {
            outcome.notes.push(format!(
                "The environment `{original}` already exists; the import was saved as `{}`.",
                environment.name
            ));
        }
        repository.save_environment(root, &environment)?;
        for (_, name, value) in preview.secrets.iter().filter(|(env, _, _)| *env == original) {
            match store_secret(secrets, workspace.config.id, &environment.name, name, value) {
                Ok(()) => outcome.secrets_stored += 1,
                Err(message) => outcome.notes.push(format!(
                    "The secret `{name}` could not be stored ({message}); set it from the Environments panel."
                )),
            }
        }
        outcome.environments.push(environment.name);
    }
    Ok(outcome)
}

fn store_secret(
    secrets: &dyn SecretStore,
    workspace: WorkspaceId,
    environment: &str,
    name: &str,
    value: &str,
) -> Result<(), String> {
    secrets
        .set(
            &SecretReference {
                workspace,
                environment: Some(environment.to_string()),
                name: name.to_string(),
            },
            value,
        )
        .map_err(|error| error.to_string())
}
