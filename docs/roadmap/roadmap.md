# Roadmap

## Done (phases 0 to 4)

Workspace and build foundation, GPUI shell, HTTP engine, request editor,
response viewer, `.relay` storage, variables, environments, secrets, history,
import (cURL, Postman, OpenAPI/Swagger), code snippets, command palette,
themes, session restore.

## Not built yet

| Area | Notes |
| --- | --- |
| Script execution | Scripts are stored only (ADR 6). Needs a sandboxed engine and a trust prompt for imported collections. |
| Tests and assertions | No Tests tab or test results panel yet; depends on scripting. |
| CLI | `relay-core` has no GPUI dependency, so a `relay run` binary can sit on it. |
| WebSocket, SSE, gRPC, GraphQL helpers | HTTP only today. |
| Mock servers, extensions, MCP / agent access | Not started. |
| HAR and Bruno import, Postman export | Not started. |
| OAuth 2, AWS SigV4, digest auth | Bearer, basic and API key only. |
| Client certificates, custom CA bundles | TLS uses the system roots; verification can be turned off per request. |
| HTML preview | HTML responses are shown as highlighted text. Rendering needs a safe, script-free renderer. |
| Find and replace across requests | Global search is read-only. |
| Variable highlighting in single-line inputs | The URL bar autocompletes variables but does not color them. |
| Linux and macOS | Should build; untested. |
| Code signing, auto-update | There is an unsigned Windows installer (`scripts/build-installer.ps1`). |
