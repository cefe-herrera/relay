# Import and export — specification

## Import
- cURL commands (also by pasting one into the URL bar).
- Postman collections v2.0 / v2.1 and Postman environments.
- OpenAPI 3.x and Swagger 2.0, JSON or YAML.
- Show a preview first: what was recognized, how many requests, warnings.
- Never overwrite: a name that exists gets a numeric suffix.
- Values that look like secrets in a Postman environment go to the credential store, not to files.

## Safety
- A cURL command is tokenized like a shell would, then read as data. Nothing is executed; `$(...)`, backticks and pipes are plain text.
- Scripts in imported collections are stored, never run.
- Files larger than 32 MB are refused.

## Export
- Code for the current request: cURL, Rust (reqwest), Java HttpClient, Spring WebClient, JavaScript fetch, Axios, Python requests, Go.
- Variables are resolved; secrets are masked.
- The workspace itself is already an export: plain `.http` files.
