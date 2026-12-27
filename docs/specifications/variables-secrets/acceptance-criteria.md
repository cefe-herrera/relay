# Variables, environments and secrets — acceptance criteria

Covered by `cargo test -p relay-variables -p relay-core -p relay-secrets`:

- A nearer scope overrides a farther one.
- Nested references resolve; a cycle is an error naming the variables.
- Unknown variables are listed, all of them, not just the first.
- With `reveal = false` the output contains the mask and the store is not read.
- A request using `{{secret:x}}` runs with the real value, and the stored history row does not contain it.
- Inherited auth comes from the nearest folder that sets one.
- A hand-written `Authorization` header is not replaced.

Checked by hand on Windows: a secret saved in the environment editor appears in Windows Credential Manager under `relay` and not in `environments/*.toml`.
