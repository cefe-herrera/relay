# Request engine — acceptance criteria

Covered by `cargo test -p relay-http` and `cargo test -p relay-core`:

- A GET returns status, headers, body and metrics.
- JSON, form and multipart bodies arrive at the server as sent.
- A redirect chain is followed, recorded, and stops at the limit with `TooManyRedirects`.
- With redirects off, the 3xx response itself is returned.
- A slow response past the timeout ends as `TimedOut`; a cancelled one as `Cancelled`, promptly.
- A body larger than the memory limit is spilled and its full size reported.
- Compressed responses are decoded.
- Connecting to a closed port fails as a connection error.
- Credentials are not forwarded to another origin.
- The recorded history entry contains no secret value.
