# Import and export — design

- `relay-importers::import_any` sniffs the input (JSON, YAML or a `curl` line) and dispatches to `curl.rs`, `postman.rs` or `openapi.rs`. Each returns an `ImportPreview { collections, environments, secrets, warnings }` built from domain types, so the UI and the writer do not know the source format.
- `relay-core::apply_import` writes the preview through `FsWorkspace::write_import`, picking free names, and stores secret values through `SecretStore`.
- `relay-exporters` implements `RequestExporter` once per language over a shared `View` of the resolved request; string quoting is per language.
