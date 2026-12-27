//! Secrets in the operating system's credential store (Windows Credential
//! Manager, macOS Keychain, the Linux kernel keyring).
//!
//! Values never touch a workspace file, a log line or the history.

use std::collections::HashMap;
use std::sync::Mutex;

use relay_domain::SecretReference;
use relay_domain::ports::{SecretError, SecretStore};

/// Service name every Relay credential is filed under.
pub const SERVICE: &str = "relay";

/// The account name of a secret: unique per workspace and environment.
fn account(reference: &SecretReference) -> String {
    match &reference.environment {
        Some(environment) => {
            format!("{}/env/{environment}/{}", reference.workspace, reference.name)
        }
        None => format!("{}/workspace/{}", reference.workspace, reference.name),
    }
}

/// The system credential store.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(reference: &SecretReference) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(SERVICE, &account(reference)).map_err(map_error)
    }
}

fn map_error(error: keyring::Error) -> SecretError {
    match error {
        keyring::Error::NoStorageAccess(inner) => SecretError::Unavailable(inner.to_string()),
        keyring::Error::PlatformFailure(inner) => SecretError::Unavailable(inner.to_string()),
        other => SecretError::Backend(other.to_string()),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, reference: &SecretReference) -> Result<Option<String>, SecretError> {
        match Self::entry(reference)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_error(error)),
        }
    }

    fn set(&self, reference: &SecretReference, value: &str) -> Result<(), SecretError> {
        Self::entry(reference)?.set_password(value).map_err(map_error)
    }

    fn delete(&self, reference: &SecretReference) -> Result<(), SecretError> {
        match Self::entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_error(error)),
        }
    }
}

/// Secrets held in memory only: for tests and for running without a
/// credential store (headless CI).
#[derive(Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn values(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        match self.values.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, reference: &SecretReference) -> Result<Option<String>, SecretError> {
        Ok(self.values().get(&account(reference)).cloned())
    }

    fn set(&self, reference: &SecretReference, value: &str) -> Result<(), SecretError> {
        self.values().insert(account(reference), value.to_string());
        Ok(())
    }

    fn delete(&self, reference: &SecretReference) -> Result<(), SecretError> {
        self.values().remove(&account(reference));
        Ok(())
    }
}

/// Reads `name` for an environment, falling back to the workspace-wide secret.
pub fn lookup(
    store: &dyn SecretStore,
    workspace: relay_domain::WorkspaceId,
    environment: Option<&str>,
    name: &str,
) -> Result<Option<String>, SecretError> {
    if let Some(environment) = environment {
        let scoped = SecretReference {
            workspace,
            environment: Some(environment.to_string()),
            name: name.to_string(),
        };
        if let Some(value) = store.get(&scoped)? {
            return Ok(Some(value));
        }
    }
    store.get(&SecretReference { workspace, environment: None, name: name.to_string() })
}

#[cfg(test)]
mod tests {
    use relay_domain::WorkspaceId;

    use super::*;

    fn reference(workspace: WorkspaceId, environment: Option<&str>, name: &str) -> SecretReference {
        SecretReference {
            workspace,
            environment: environment.map(str::to_string),
            name: name.into(),
        }
    }

    #[test]
    fn environment_secrets_shadow_workspace_secrets() {
        let store = MemoryStore::new();
        let workspace = WorkspaceId::new();
        store.set(&reference(workspace, None, "password"), "shared").expect("sets");
        store
            .set(&reference(workspace, Some("staging"), "password"), "staging-only")
            .expect("sets");
        assert_eq!(
            lookup(&store, workspace, Some("staging"), "password").expect("reads").as_deref(),
            Some("staging-only")
        );
        assert_eq!(
            lookup(&store, workspace, Some("local"), "password").expect("reads").as_deref(),
            Some("shared")
        );
        assert_eq!(
            lookup(&store, workspace, None, "password").expect("reads").as_deref(),
            Some("shared")
        );
        assert_eq!(lookup(&store, workspace, None, "missing").expect("reads"), None);
    }

    #[test]
    fn workspaces_are_isolated() {
        let store = MemoryStore::new();
        let (a, b) = (WorkspaceId::new(), WorkspaceId::new());
        store.set(&reference(a, None, "token"), "a-token").expect("sets");
        assert_eq!(lookup(&store, b, None, "token").expect("reads"), None);
        store.delete(&reference(a, None, "token")).expect("deletes");
        store.delete(&reference(a, None, "token")).expect("deleting twice is fine");
        assert_eq!(lookup(&store, a, None, "token").expect("reads"), None);
    }

    /// Talks to the real credential store; run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "writes to the operating system's credential store"]
    fn the_system_store_round_trips() {
        let store = KeyringStore;
        let secret = reference(WorkspaceId::new(), Some("test"), "relay-self-test");
        store.set(&secret, "s3cr3t value").expect("sets");
        assert_eq!(store.get(&secret).expect("reads").as_deref(), Some("s3cr3t value"));
        store.delete(&secret).expect("deletes");
        assert_eq!(store.get(&secret).expect("reads"), None);
    }
}
