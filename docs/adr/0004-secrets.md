# 4. Secrets stay in the OS credential store

**Status:** accepted

**Decision.** A secret is referenced as `{{secret:name}}`. Environment files
list secret *names*; values are stored with `keyring` under the service
`relay`, keyed by workspace id, environment and name.

**Consequences.**
- Nothing secret can reach a commit through Relay's own files.
- `prepare(.., reveal = false)` never reads the store and yields `••••••`; it
  is what snippets, previews and the problems list use.
- When a request runs, the values it used travel with it so history, console
  and error messages can mask them, including the base64 form used by Basic auth.
- A workspace cloned on another machine has the names but not the values;
  the request fails with a message that says which secret is missing.
- Auth fields typed literally into a request *are* saved in its file. The
  auth form says so and points to `{{secret:name}}`.
