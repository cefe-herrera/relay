# Request engine — tasks

- [x] Domain types: `ResolvedRequest`, `Response`, `ResponseBody`, `ExecutionState`, `ExecutionError`, `CancelToken`
- [x] Body building for raw, form, multipart and file bodies
- [x] Manual redirects with timeline entries
- [x] Streaming with memory limit and spill to disk
- [x] Timeout and cancellation
- [x] Cookie jar
- [x] Proxy and TLS options
- [x] Engine wrapper with event channel (`relay-core`)
- [x] Integration tests against a local server (`crates/relay-http/tests/http.rs`)
- [ ] Client certificates and custom CA bundles
- [ ] WebSocket, SSE, gRPC
