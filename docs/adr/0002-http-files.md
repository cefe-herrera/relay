# 2. Requests are `.http` files

**Status:** accepted

**Context.** Requests must live in Git, diff well and be readable without Relay.

**Decision.** Store requests in the `.http` format that JetBrains IDEs and the
VS Code REST Client read (`###` separators, request line, headers, blank line,
body, `@var = value`). Data that format has no place for (stable id, disabled
rows, descriptions, auth type, per-request settings) goes in `# @directive`
comment lines. Folder and workspace settings and environments are TOML.

**Consequences.**
- A file written by Relay runs in other tools, and a hand-written file opens in Relay.
- Comments in the preamble and before requests are kept on save.
- Before writing, the serialized text is parsed back and compared with the
  request; if it would not round-trip, the save is refused instead of losing data.
