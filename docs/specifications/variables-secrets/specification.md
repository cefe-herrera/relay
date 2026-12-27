# Variables, environments and secrets — specification

## Variables
- Syntax: `{{name}}`, `{{secret:name}}`, dynamic `{{$uuid}}`, `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$randomInt}}` and the others listed by autocomplete.
- Usable in the URL, parameters, headers, body, auth fields and file paths.
- Precedence, strongest first: request, execution, nearest folder, parent folders, collection, environment, workspace, global.
- Variables may reference variables. Cycles are detected and reported.
- An unresolved variable stops the request with a message naming it.
- Autocomplete after `{{` shows each name with the scope it comes from.

## Environments
- Named sets of variables per workspace; one active at a time, chosen in the title bar.

## Secrets
- Values are stored only in the OS credential store.
- Never written to workspace files, history, console, logs or error messages.
- Masked wherever a resolved request is displayed.

## Auth
- None, Bearer, Basic, API key (header or query); inherit from folder, collection or workspace.
- A header written by hand wins over generated auth.
