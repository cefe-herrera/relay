# Variables, environments and secrets — design

- `relay-variables`: `tokenize` splits text into literal and variable segments; `Resolver` holds ordered `VariableLayer`s and resolves recursively with a visiting set for cycle detection. Dynamic values come from a `DynamicSource` so tests are deterministic.
- `relay-core::prepare` builds the layers for a request (`layers_for`), resolves every field, applies the effective auth through `providers`, and returns `Prepared { request, secret_values, warnings }`.
- `reveal = false` substitutes `••••••` for secrets without touching the store; previews, snippets and the problems list use it.
- `relay-secrets::KeyringStore` implements `SecretStore` with the `keyring` crate; `MemoryStore` is for tests. Keys are `workspace-id/environment/name`.
- History entries are built from `ResolvedRequest::redact`, which masks secret values (and their Basic-auth encoding) and credential headers.
- See ADR 4.
