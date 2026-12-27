use std::path::{Path, PathBuf};

use notify::{RecursiveMode, Watcher};

use crate::RELAY_DIR;

/// Keeps the file watch alive; dropping it stops the watch.
pub struct WorkspaceWatcher {
    _watcher: notify::RecommendedWatcher,
}

/// Watches `<root>/.relay` and calls `on_change` with the paths that changed.
/// Relay's own temporary files are filtered out. The callback runs on the
/// watcher's thread: hand the paths to the application and return.
pub fn watch(
    root: &Path,
    on_change: impl Fn(Vec<PathBuf>) + Send + 'static,
) -> Result<WorkspaceWatcher, String> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        let paths: Vec<PathBuf> = event
            .paths
            .into_iter()
            .filter(|path| {
                !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
            })
            .collect();
        if !paths.is_empty() {
            on_change(paths);
        }
    })
    .map_err(|e| e.to_string())?;
    watcher.watch(&root.join(RELAY_DIR), RecursiveMode::Recursive).map_err(|e| e.to_string())?;
    Ok(WorkspaceWatcher { _watcher: watcher })
}
