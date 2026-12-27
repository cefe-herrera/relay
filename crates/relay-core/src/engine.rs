use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use relay_domain::ports::{HistoryRepository, RepositoryError, RequestExecutor, SecretStore};
use relay_domain::{
    CancelToken, ExecutionContext, ExecutionError, ExecutionErrorKind, ExecutionId, ExecutionState,
    HistoryEntry, HistoryFilter, RequestDefinition, Response, WorkspaceId,
};
use relay_http::HttpExecutor;
use relay_storage::Storage;

use crate::history::build_entry;
use crate::prepare::{Prepared, RequestScope, prepare};
use crate::settings::{RecentWorkspace, Settings};

const SETTINGS_SCOPE: &str = "app";
const SETTINGS_KEY: &str = "settings";
const RECENT_KEY: &str = "recent_workspaces";

/// What an execution reports while it runs. The last event is always
/// `Finished`.
#[derive(Clone, Debug)]
pub enum ExecutionEvent {
    State(ExecutionState),
    /// Body bytes received so far and the total, if the server announced it.
    Progress {
        received: u64,
        total: Option<u64>,
    },
    Finished(Box<Result<Response, ExecutionError>>),
}

/// A running execution: its identity, its events and the means to stop it.
pub struct ExecutionHandle {
    pub id: ExecutionId,
    pub events: async_channel::Receiver<ExecutionEvent>,
    cancel: CancelToken,
}

impl ExecutionHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Waits for the result, discarding progress. For callers without an
    /// event loop (CLI, tests).
    pub fn wait_blocking(self) -> Result<Response, ExecutionError> {
        while let Ok(event) = self.events.recv_blocking() {
            if let ExecutionEvent::Finished(result) = event {
                return *result;
            }
        }
        Err(ExecutionError::new(ExecutionErrorKind::Other, "The execution ended without a result."))
    }
}

/// What the history needs to know about a run besides its outcome.
#[derive(Clone, Debug, Default)]
pub struct RunInfo {
    pub workspace: Option<WorkspaceId>,
    pub environment: Option<String>,
    pub definition: Option<RequestDefinition>,
}

struct Inner {
    runtime: tokio::runtime::Runtime,
    executor: Arc<dyn RequestExecutor>,
    secrets: Arc<dyn SecretStore>,
    storage: Arc<Storage>,
    settings: RwLock<Settings>,
    active: AtomicUsize,
    data_dir: PathBuf,
}

/// The application core. Cheap to clone; every clone shares the same engine.
#[derive(Clone)]
pub struct Relay {
    inner: Arc<Inner>,
}

impl Relay {
    /// Opens the core on `data_dir` (database, temporary response files) with
    /// the system credential store.
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        Self::with_secrets(data_dir, Arc::new(relay_secrets::KeyringStore))
    }

    pub fn with_secrets(data_dir: &Path, secrets: Arc<dyn SecretStore>) -> anyhow::Result<Self> {
        let storage = Arc::new(Storage::open(&data_dir.join("relay.db"))?);
        let executor = HttpExecutor::new(data_dir.join("tmp"));
        // Bodies spilled by an earlier session are of no use to this one.
        executor.clear_spilled();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("relay-engine")
            .enable_all()
            .build()?;
        let settings =
            storage.get_value::<Settings>(SETTINGS_SCOPE, SETTINGS_KEY)?.unwrap_or_default();
        Ok(Self {
            inner: Arc::new(Inner {
                runtime,
                executor: Arc::new(executor),
                secrets,
                storage,
                settings: RwLock::new(settings),
                active: AtomicUsize::new(0),
                data_dir: data_dir.to_path_buf(),
            }),
        })
    }

    /// The default data directory: `%APPDATA%\Relay`, `~/.local/share/relay`, ...
    /// `RELAY_HOME` overrides it.
    pub fn default_data_dir() -> PathBuf {
        if let Some(home) = std::env::var_os("RELAY_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home);
        }
        dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Relay")
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    pub fn storage(&self) -> &Storage {
        &self.inner.storage
    }

    pub fn secrets(&self) -> &dyn SecretStore {
        self.inner.secrets.as_ref()
    }

    pub fn settings(&self) -> Settings {
        match self.inner.settings.read() {
            Ok(settings) => settings.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn update_settings(
        &self,
        change: impl FnOnce(&mut Settings),
    ) -> Result<Settings, RepositoryError> {
        let updated = {
            let mut settings = match self.inner.settings.write() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            change(&mut settings);
            settings.clone()
        };
        self.inner.storage.set_value(SETTINGS_SCOPE, SETTINGS_KEY, &updated)?;
        Ok(updated)
    }

    pub fn recent_workspaces(&self) -> Vec<RecentWorkspace> {
        self.inner.storage.get_value(SETTINGS_SCOPE, RECENT_KEY).ok().flatten().unwrap_or_default()
    }

    /// Moves `workspace` to the front of the recent list.
    pub fn remember_workspace(&self, workspace: RecentWorkspace) {
        let mut recent = self.recent_workspaces();
        recent.retain(|r| r.root != workspace.root);
        recent.insert(0, workspace);
        recent.truncate(12);
        if let Err(error) = self.inner.storage.set_value(SETTINGS_SCOPE, RECENT_KEY, &recent) {
            tracing::warn!(%error, "the recent workspaces list was not saved");
        }
    }

    pub fn forget_workspace(&self, root: &Path) {
        let mut recent = self.recent_workspaces();
        recent.retain(|r| r.root != root);
        let _ = self.inner.storage.set_value(SETTINGS_SCOPE, RECENT_KEY, &recent);
    }

    /// Resolves a request for sending (`reveal`) or for display.
    pub fn prepare(
        &self,
        request: &RequestDefinition,
        scope: &RequestScope<'_>,
        reveal: bool,
    ) -> Result<Prepared, ExecutionError> {
        let settings = self.settings();
        let scope = RequestScope { globals: &settings.globals, ..*scope };
        prepare(request, &scope, self.inner.secrets.as_ref(), &settings.limits(), reveal)
    }

    /// Number of executions running right now.
    pub fn active_executions(&self) -> usize {
        self.inner.active.load(Ordering::SeqCst)
    }

    /// Starts sending `prepared` and returns immediately. Progress and the
    /// result arrive on the handle's channel; the history records the outcome.
    pub fn execute(&self, prepared: Prepared, info: RunInfo) -> ExecutionHandle {
        let (sender, events) = async_channel::unbounded();
        let mut context = ExecutionContext::new();
        let id = context.id;
        let cancel = context.cancel.clone();
        let progress_sender = sender.clone();
        context.progress = Some(Arc::new(move |received, total| {
            let _ = progress_sender.try_send(ExecutionEvent::Progress { received, total });
        }));

        let inner = self.inner.clone();
        inner.active.fetch_add(1, Ordering::SeqCst);
        self.inner.runtime.spawn(async move {
            let _ = sender.try_send(ExecutionEvent::State(ExecutionState::Running));
            let request = prepared.request.clone();
            let started_at_ms = now_ms();
            let result = inner.executor.execute(prepared.request, context).await;
            inner.active.fetch_sub(1, Ordering::SeqCst);

            let save = match inner.settings.read() {
                Ok(settings) => settings.save_history,
                Err(poisoned) => poisoned.into_inner().save_history,
            };
            if save && let Some(definition) = info.definition.clone() {
                let entry = build_entry(&definition, &request, &result, &info, started_at_ms);
                let storage = inner.storage.clone();
                // SQLite is synchronous: keep it off the async workers.
                let recorded = tokio::task::spawn_blocking(move || storage.record(&entry)).await;
                if let Ok(Err(error)) = recorded {
                    tracing::warn!(%error, "the execution was not added to the history");
                }
            }
            let _ = sender.try_send(ExecutionEvent::Finished(Box::new(result)));
        });
        ExecutionHandle { id, events, cancel }
    }

    pub fn history(&self, filter: &HistoryFilter) -> Result<Vec<HistoryEntry>, RepositoryError> {
        self.inner.storage.list(filter)
    }

    pub fn clear_history(&self, workspace: Option<WorkspaceId>) -> Result<(), RepositoryError> {
        self.inner.storage.clear(workspace)
    }

    /// Runs `work` on the engine's blocking pool and delivers its result on a
    /// channel, so slow file or database work never runs on a UI thread.
    pub fn background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> async_channel::Receiver<T> {
        let (sender, receiver) = async_channel::bounded(1);
        self.inner.runtime.spawn_blocking(move || {
            let _ = sender.try_send(work());
        });
        receiver
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// The state an outcome leaves an execution in.
pub fn state_of(result: &Result<Response, ExecutionError>) -> ExecutionState {
    match result {
        Ok(_) => ExecutionState::Completed,
        Err(error) => match error.kind {
            ExecutionErrorKind::Cancelled => ExecutionState::Cancelled,
            ExecutionErrorKind::Timeout => ExecutionState::TimedOut,
            _ => ExecutionState::Failed,
        },
    }
}
