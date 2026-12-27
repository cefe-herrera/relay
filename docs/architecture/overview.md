# Architecture

Relay is a modular monolith: one process, one executable, a Cargo workspace
whose crates only depend inward.

```
apps/desktop ──► relay-ui ──► relay-theme
     │
     ▼
relay-core ──► relay-http        (reqwest, tokio)
     │    ──► relay-workspace   (files, notify)
     │    ──► relay-storage     (rusqlite)
     │    ──► relay-secrets     (keyring)
     │    ──► relay-importers / relay-exporters
     │    ──► relay-variables
     ▼
relay-domain   (entities, errors, ports; no I/O)
```

## Layers

**Domain (`relay-domain`).** Requests, bodies, auth, variables, workspaces,
responses, execution states (`Idle`, `Preparing`, `Running`, `Completed`,
`Failed`, `Cancelled`, `TimedOut`), and the ports the rest implements:
`WorkspaceRepository`, `RequestRepository`, `HistoryRepository`,
`SecretStore`, `RequestExporter`. It has no dependency on GPUI, SQLite,
reqwest or the file system.

**Infrastructure.** One crate per port. `relay-http` executes a
`ResolvedRequest` and reports progress; `relay-workspace` reads and writes
`.relay/`; `relay-storage` keeps history and key-value state in SQLite;
`relay-secrets` talks to the OS credential store.

**Application (`relay-core`).** `Relay` is the composition root for
everything that is not a window. It owns the tokio runtime, the HTTP client,
storage and secrets, and exposes what a front end needs: `prepare` (variables
and auth into a concrete request), `execute` (returns a handle with an event
channel and `cancel`), history, settings, import, search. A CLI could be
built on it without touching the desktop crate.

**Presentation (`relay-theme`, `relay-ui`, `apps/desktop`).** `relay-theme`
is plain data: palettes and the size scale. `relay-ui` turns it into GPUI
controls. `apps/desktop` holds one root view, `RelayApp`, with all interface
state; views are functions of that state.

## Threads

- The **UI thread** runs GPUI. It never does file, database, keyring or
  network work.
- Relay's **tokio runtime** (owned by `relay-core`) runs requests and, on its
  blocking pool, everything else that can wait. Results come back over
  `async-channel`, which GPUI's executor can await directly, so no runtime is
  entered from the UI thread. `RelayApp::background(work, done)` wraps this.
- Cancellation is a runtime-free token in the domain; the executor selects on
  it at every await point.

## A request, start to finish

1. The tab's inputs become a `RequestDefinition` (`RequestTab::definition`).
2. `relay_core::prepare` builds the variable layers for the request's place in
   the tree, resolves `{{...}}`, applies inherited auth, and returns a
   `ResolvedRequest` plus the secret values it used.
3. `Relay::execute` runs it on tokio. Redirects are followed by hand so each
   hop appears in the timeline and credentials are dropped when the origin changes.
   The body is collected in memory up to a limit and then spilled to a temporary file.
4. Events (`State`, `Progress`, `Finished`) arrive on a channel; the tab updates.
5. A redacted copy goes to history: secret values and credential headers are masked first.

## Files on disk

```
<workspace>/.relay/
  workspace.toml            name, id, variables, default auth
  environments/<name>.toml  variables and the *names* of secrets
  collections/<collection>/
    folder.toml             optional: auth, variables, order
    <request>.http          one or more requests per file
```

`.http` follows the format the JetBrains and VS Code REST clients read;
Relay-only data is carried in `# @directive` comment lines those tools ignore.
Writes are atomic (temporary file, then rename). Before overwriting, Relay
compares the file's content hash with the one it loaded and refuses on mismatch.
A request is only written if parsing the result gives the same request back.

## Decisions

See `docs/adr/`.
