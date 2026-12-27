# Working on Relay

Relay is a native API client. Read `docs/architecture/overview.md` first.

## Rules

- **Layering.** `relay-domain` depends on nothing of ours and on no I/O, UI,
  HTTP or database crate. `relay-core` and everything below it never depend
  on GPUI. Only `relay-ui` and `apps/desktop` do.
- **Never block the UI thread.** File, database, keyring and network work goes
  through `RelayApp::background` or the engine's async API.
- **Secrets.** Values go to the OS credential store and nowhere else: not to
  files, not to logs, not to history, not to error messages. `prepare(..,
  reveal = false)` is the only thing previews and snippets may use.
- **Imports are data.** A cURL command is tokenized and read; nothing is run.
  Remote HTML and JavaScript are shown as text, never executed. Scripts stored
  in requests are not executed.
- **No telemetry, no network calls the user did not ask for.**
- **Colors and sizes come from `relay-theme`.** No literals in views.
- **Do not invent GPUI APIs.** The exact GPUI snapshot is vendored under
  `vendor/gpui-pre`; grep it before using a method.
- **`vendor/` is third-party code.** Do not reformat or edit it; a needed
  change is recorded in `vendor/README.md`.

## Checks before finishing

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

For interface changes, look at the result:

```sh
cargo build -p relay-desktop
RELAY_HOME=/tmp/relay-home target/debug/relay path/to/workspace --shot out.png --shot-view "expand,palette"
```

Steps for `--shot-view` are command ids from `apps/desktop/src/overlays.rs`
(`COMMANDS`) plus the helpers in `apps/desktop/src/shot.rs`. Use a scratch
`RELAY_HOME` so tests never touch real settings or history.

## Layout

| Path | Contents |
| --- | --- |
| `crates/relay-domain` | Entities, errors, ports (traits). Pure. |
| `crates/relay-variables` | `{{variable}}` tokenizer and resolver. |
| `crates/relay-http` | Request execution on reqwest/tokio. |
| `crates/relay-workspace` | `.relay/` on disk: `.http` and TOML, atomic writes, watcher. |
| `crates/relay-storage` | SQLite: history and key-value state. |
| `crates/relay-secrets` | OS credential store. |
| `crates/relay-importers`, `relay-exporters` | cURL, Postman, OpenAPI in; snippets out. |
| `crates/relay-core` | The application: composes the above, no UI. |
| `crates/relay-theme`, `relay-ui` | Design tokens; GPUI controls. |
| `apps/desktop` | The window: state (`app.rs`), views, overlays. |

Feature specifications live in `docs/specifications/<feature>/`; decisions in `docs/adr/`.
