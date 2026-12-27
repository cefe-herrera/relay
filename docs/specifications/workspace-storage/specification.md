# Workspace storage — specification

A workspace is a folder. Everything shareable is text under `.relay/`, made to be committed.

## Must
- Requests as `.http` files readable by other REST clients; folders are directories.
- Workspace, folder and environment settings as TOML.
- Deterministic output: saving without changes produces the same bytes.
- Keep comments a person wrote in `.http` files.
- Atomic writes.
- Notice changes made outside Relay and reload; never overwrite a file that changed since it was read without asking.
- Stable request ids, so renames and moves keep history and open tabs attached.
- Report unreadable files as problems instead of failing to open the workspace.
- Create, rename, move, duplicate and delete requests and folders.
- Operational data (history, session, settings) is not in the workspace: it goes to SQLite in the user's data folder.
