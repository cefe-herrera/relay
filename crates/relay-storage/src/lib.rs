//! Local operational storage in SQLite: history, preferences, sessions.
//!
//! Nothing here is the source of truth for versionable data; deleting the
//! database loses history and window state, never a collection.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use relay_domain::ports::{HistoryRepository, RepositoryError};
use relay_domain::{HistoryEntry, HistoryFilter, HistoryId, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Schema steps, applied in order. `PRAGMA user_version` records how many ran.
const MIGRATIONS: &[&str] = &["CREATE TABLE history (
        id TEXT PRIMARY KEY,
        workspace TEXT,
        request TEXT,
        name TEXT NOT NULL,
        method TEXT NOT NULL,
        url TEXT NOT NULL,
        environment TEXT,
        state TEXT NOT NULL,
        status INTEGER,
        started_at INTEGER NOT NULL,
        total_ms REAL NOT NULL,
        body_bytes INTEGER NOT NULL,
        entry TEXT NOT NULL
    );
    CREATE INDEX history_started ON history (started_at DESC);
    CREATE INDEX history_workspace ON history (workspace, started_at DESC);
    CREATE INDEX history_request ON history (request, started_at DESC);
    CREATE TABLE kv (
        scope TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        PRIMARY KEY (scope, key)
    ) WITHOUT ROWID;"];

/// Entries kept per database; older ones are pruned as new ones arrive.
pub const HISTORY_LIMIT: u32 = 5_000;

fn db_error(error: rusqlite::Error) -> RepositoryError {
    RepositoryError::Database(error.to_string())
}

pub struct Storage {
    connection: Mutex<Connection>,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self, RepositoryError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| RepositoryError::Io {
                path: parent.display().to_string(),
                message: e.to_string(),
            })?;
        }
        let connection = Connection::open(path).map_err(db_error)?;
        // WAL keeps readers and the writer from blocking each other.
        connection.pragma_update(None, "journal_mode", "WAL").map_err(db_error)?;
        connection.pragma_update(None, "synchronous", "NORMAL").map_err(db_error)?;
        Self::prepare(connection)
    }

    pub fn open_in_memory() -> Result<Self, RepositoryError> {
        Self::prepare(Connection::open_in_memory().map_err(db_error)?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, RepositoryError> {
        connection.busy_timeout(std::time::Duration::from_secs(5)).map_err(db_error)?;
        let version: usize =
            connection.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(db_error)?;
        if version > MIGRATIONS.len() {
            return Err(RepositoryError::Database(format!(
                "the local database was written by a newer Relay (schema {version}, this version knows {})",
                MIGRATIONS.len()
            )));
        }
        for (index, step) in MIGRATIONS.iter().enumerate().skip(version) {
            let transaction = connection.transaction().map_err(db_error)?;
            transaction.execute_batch(step).map_err(db_error)?;
            transaction.pragma_update(None, "user_version", index + 1).map_err(db_error)?;
            transaction.commit().map_err(db_error)?;
        }
        Ok(Self { connection: Mutex::new(connection) })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        match self.connection.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Reads a stored value. A value that no longer parses (an older shape)
    /// reads as absent rather than failing the caller.
    pub fn get_value<T: DeserializeOwned>(
        &self,
        scope: &str,
        key: &str,
    ) -> Result<Option<T>, RepositoryError> {
        let text: Option<String> = self
            .lock()
            .query_row(
                "SELECT value FROM kv WHERE scope = ?1 AND key = ?2",
                params![scope, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        Ok(text.and_then(|text| match serde_json::from_str(&text) {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!(scope, key, %error, "stored value ignored: it no longer parses");
                None
            }
        }))
    }

    pub fn set_value<T: Serialize>(
        &self,
        scope: &str,
        key: &str,
        value: &T,
    ) -> Result<(), RepositoryError> {
        let text =
            serde_json::to_string(value).map_err(|e| RepositoryError::Database(e.to_string()))?;
        self.lock()
            .execute(
                "INSERT INTO kv (scope, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (scope, key) DO UPDATE SET value = excluded.value",
                params![scope, key, text],
            )
            .map(|_| ())
            .map_err(db_error)
    }

    pub fn remove_value(&self, scope: &str, key: &str) -> Result<(), RepositoryError> {
        self.lock()
            .execute("DELETE FROM kv WHERE scope = ?1 AND key = ?2", params![scope, key])
            .map(|_| ())
            .map_err(db_error)
    }

    pub fn history_count(&self) -> Result<u32, RepositoryError> {
        self.lock()
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .map_err(db_error)
    }
}

impl HistoryRepository for Storage {
    fn record(&self, entry: &HistoryEntry) -> Result<(), RepositoryError> {
        let json =
            serde_json::to_string(entry).map_err(|e| RepositoryError::Database(e.to_string()))?;
        let connection = self.lock();
        connection
            .execute(
                "INSERT OR REPLACE INTO history
                 (id, workspace, request, name, method, url, environment, state, status, started_at, total_ms, body_bytes, entry)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    entry.id.to_string(),
                    entry.workspace.map(|w| w.to_string()),
                    entry.request.map(|r| r.to_string()),
                    entry.name,
                    entry.method,
                    entry.url,
                    entry.environment,
                    entry.state.label(),
                    entry.status,
                    entry.metrics.started_at_ms,
                    entry.metrics.total_ms,
                    entry.metrics.body_bytes as i64,
                    json,
                ],
            )
            .map_err(db_error)?;
        connection
            .execute(
                "DELETE FROM history WHERE id IN (
                    SELECT id FROM history ORDER BY started_at DESC, id DESC LIMIT -1 OFFSET ?1
                 )",
                params![HISTORY_LIMIT],
            )
            .map_err(db_error)?;
        Ok(())
    }

    fn list(&self, filter: &HistoryFilter) -> Result<Vec<HistoryEntry>, RepositoryError> {
        let search = filter.search.trim().to_lowercase();
        let pattern =
            format!("%{}%", search.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let limit = if filter.limit == 0 { 100 } else { filter.limit };
        let connection = self.lock();
        let mut statement = connection
            .prepare_cached(
                "SELECT entry FROM history
                 WHERE (?1 IS NULL OR workspace = ?1)
                   AND (?2 IS NULL OR request = ?2)
                   AND (?3 = '' OR lower(name) LIKE ?4 ESCAPE '\\' OR lower(url) LIKE ?4 ESCAPE '\\' OR lower(method) LIKE ?4 ESCAPE '\\')
                 ORDER BY started_at DESC, id DESC
                 LIMIT ?5 OFFSET ?6",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(
                params![
                    filter.workspace.map(|w| w.to_string()),
                    filter.request.map(|r| r.to_string()),
                    search,
                    pattern,
                    limit,
                    filter.offset,
                ],
                |row| row.get::<_, String>(0),
            )
            .map_err(db_error)?;
        let mut entries = Vec::new();
        for row in rows {
            let text = row.map_err(db_error)?;
            match serde_json::from_str(&text) {
                Ok(entry) => entries.push(entry),
                Err(error) => tracing::warn!(%error, "history entry skipped: it no longer parses"),
            }
        }
        Ok(entries)
    }

    fn get(&self, id: HistoryId) -> Result<Option<HistoryEntry>, RepositoryError> {
        let text: Option<String> = self
            .lock()
            .query_row("SELECT entry FROM history WHERE id = ?1", params![id.to_string()], |row| {
                row.get(0)
            })
            .optional()
            .map_err(db_error)?;
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn delete(&self, id: HistoryId) -> Result<(), RepositoryError> {
        self.lock()
            .execute("DELETE FROM history WHERE id = ?1", params![id.to_string()])
            .map(|_| ())
            .map_err(db_error)
    }

    fn clear(&self, workspace: Option<WorkspaceId>) -> Result<(), RepositoryError> {
        let connection = self.lock();
        match workspace {
            Some(workspace) => connection.execute(
                "DELETE FROM history WHERE workspace = ?1",
                params![workspace.to_string()],
            ),
            None => connection.execute("DELETE FROM history", []),
        }
        .map(|_| ())
        .map_err(db_error)
    }
}

#[cfg(test)]
mod tests {
    use relay_domain::{ExecutionMetrics, ExecutionState, RequestDefinition};

    use super::*;

    fn entry(
        name: &str,
        url: &str,
        started_at_ms: i64,
        workspace: Option<WorkspaceId>,
    ) -> HistoryEntry {
        let definition = RequestDefinition::new(name);
        HistoryEntry {
            id: HistoryId::new(),
            workspace,
            request: Some(definition.id),
            name: name.into(),
            method: "GET".into(),
            url: url.into(),
            environment: Some("local".into()),
            state: ExecutionState::Completed,
            status: Some(200),
            error: None,
            metrics: ExecutionMetrics {
                started_at_ms,
                total_ms: 12.5,
                body_bytes: 42,
                ..Default::default()
            },
            definition,
            response_headers: vec![("Content-Type".into(), "application/json".into())],
            response_preview: Some("{\"ok\":true}".into()),
            response_truncated: false,
        }
    }

    #[test]
    fn history_is_listed_newest_first_and_paged() {
        let storage = Storage::open_in_memory().expect("opens");
        for i in 0..25 {
            storage
                .record(&entry(&format!("Request {i}"), "https://a.test/x", 1000 + i, None))
                .expect("records");
        }
        let first =
            storage.list(&HistoryFilter { limit: 10, ..Default::default() }).expect("lists");
        assert_eq!(first.len(), 10);
        assert_eq!(first[0].name, "Request 24");
        let last = storage
            .list(&HistoryFilter { limit: 10, offset: 20, ..Default::default() })
            .expect("lists");
        assert_eq!(last.len(), 5);
        assert_eq!(last[4].name, "Request 0");
        assert_eq!(storage.get(first[0].id).expect("gets"), Some(first[0].clone()));
    }

    #[test]
    fn history_filters_by_workspace_request_and_text() {
        let storage = Storage::open_in_memory().expect("opens");
        let workspace = WorkspaceId::new();
        let login = entry("Login", "https://a.test/auth/login", 1, Some(workspace));
        storage.record(&login).expect("records");
        storage
            .record(&entry("List 100%", "https://a.test/customers", 2, Some(workspace)))
            .expect("records");
        storage
            .record(&entry("Other", "https://b.test/x", 3, Some(WorkspaceId::new())))
            .expect("records");

        let in_workspace = storage
            .list(&HistoryFilter { workspace: Some(workspace), ..Default::default() })
            .expect("lists");
        assert_eq!(in_workspace.len(), 2);
        let by_request = storage
            .list(&HistoryFilter { request: login.request, ..Default::default() })
            .expect("lists");
        assert_eq!(by_request.len(), 1);
        let by_text = storage
            .list(&HistoryFilter { search: "CUSTOMERS".into(), ..Default::default() })
            .expect("lists");
        assert_eq!(by_text.len(), 1);
        // `%` and `_` are literal in searches.
        let literal = storage
            .list(&HistoryFilter { search: "100%".into(), ..Default::default() })
            .expect("lists");
        assert_eq!(literal.len(), 1);
        let none = storage
            .list(&HistoryFilter { search: "a_test".into(), ..Default::default() })
            .expect("lists");
        assert!(none.is_empty());

        storage.delete(login.id).expect("deletes");
        storage.clear(Some(workspace)).expect("clears");
        assert_eq!(storage.history_count().expect("counts"), 1);
        storage.clear(None).expect("clears");
        assert_eq!(storage.history_count().expect("counts"), 0);
    }

    #[test]
    fn values_persist_across_reopens_and_survive_shape_changes() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("nested").join("relay.db");
        {
            let storage = Storage::open(&path).expect("opens");
            storage
                .set_value("session", "tabs", &vec!["a".to_string(), "b".to_string()])
                .expect("sets");
            storage.set_value("session", "tabs", &vec!["c".to_string()]).expect("replaces");
            storage.record(&entry("Kept", "https://a.test", 1, None)).expect("records");
        }
        let storage = Storage::open(&path).expect("reopens");
        assert_eq!(
            storage.get_value::<Vec<String>>("session", "tabs").expect("gets"),
            Some(vec!["c".to_string()])
        );
        assert_eq!(storage.get_value::<u32>("session", "tabs").expect("gets"), None);
        assert_eq!(storage.get_value::<u32>("session", "missing").expect("gets"), None);
        assert_eq!(storage.history_count().expect("counts"), 1);
        storage.remove_value("session", "tabs").expect("removes");
        assert_eq!(storage.get_value::<Vec<String>>("session", "tabs").expect("gets"), None);
    }
}
