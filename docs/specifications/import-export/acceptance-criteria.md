# Import and export — acceptance criteria

Covered by `cargo test -p relay-importers -p relay-exporters -p relay-core`:

- Typical cURL commands from browser dev tools and API docs produce the same method, URL, headers and body.
- A cURL command containing `$(rm -rf ~)` or backticks imports that text literally and runs nothing.
- Postman folders become folders; collection auth is inherited; disabled rows stay disabled.
- OpenAPI paths become requests grouped by tag, with path parameters as variables.
- Importing twice creates a second, suffixed collection and leaves the first untouched.
- Each snippet contains the method, URL, headers and body, correctly quoted.
- No snippet contains a secret value.
