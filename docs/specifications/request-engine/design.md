# Request engine — design

`relay_http::HttpExecutor` takes a `ResolvedRequest`, `ExecutionLimits`, a `CancelToken` and a progress callback and returns `Result<Response, ExecutionError>`.

- One shared `reqwest::Client` per TLS mode (verified / unverified), built lazily, so connections are pooled.
- Redirects are disabled in reqwest and followed in `redirect.rs` (ADR 3): 301/302/303 turn into GET where browsers do, 307/308 keep method and body, credentials are dropped across origins.
- The body stream is read chunk by chunk. Up to `max_in_memory` it accumulates in a buffer; past that it is written to a temporary file and only a preview stays in memory (`ResponseBody::Spilled`).
- Every await is raced against the cancel token and the deadline.
- `relay-core::Relay::execute` spawns the executor on tokio and forwards `State`, `Progress` and `Finished` over an `async-channel` that the UI awaits.
- Cookies: a small jar in `cookies.rs`, applied per hop, cleared when Relay exits.
