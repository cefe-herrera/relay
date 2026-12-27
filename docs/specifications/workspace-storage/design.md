# Workspace storage — design

`relay-workspace::FsWorkspace` implements `WorkspaceRepository` and `RequestRepository`.

- `http_file.rs` parses and serializes `.http`. Relay-only data sits in `# @directive` lines (ADR 2). A file may hold several requests; Relay writes one per file for new requests.
- `toml_files.rs` maps `workspace.toml`, `folder.toml` and `environments/*.toml`, with a `version` field and a `migrate` step.
- Writes go to a temporary sibling and are renamed over the target.
- Each loaded request carries the FNV-1a hash of its file. `save_request` takes the expected hash and returns `Conflict` when the file differs, unless forced.
- Before writing, the new text is parsed and compared with the request; a mismatch is an error, not a silent loss.
- `watcher.rs` uses `notify` on `.relay/`; the app debounces and reloads, then reconciles open tabs: clean tabs take the new content, dirty tabs are marked "changed on disk".
- Paths are checked to stay inside the workspace root.
- `relay-storage` is a single SQLite file with `history` and `kv` tables.
