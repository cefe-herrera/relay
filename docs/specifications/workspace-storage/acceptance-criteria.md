# Workspace storage — acceptance criteria

Covered by `cargo test -p relay-workspace` and `-p relay-storage`:

- Parsing then serializing a `.http` file keeps requests, comments and variables.
- Disabled parameters and headers, descriptions, auth and settings survive a round trip.
- Saving over a file that changed on disk returns `Conflict` and leaves the file alone.
- A broken file yields a problem entry; the rest of the workspace loads.
- Renaming or moving a request keeps its id.
- Paths that escape the workspace are rejected.
- History can be inserted, filtered, paged and cleared.
