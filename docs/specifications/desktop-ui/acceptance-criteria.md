# Desktop interface — acceptance criteria

Checked with `relay --shot` on Windows 11 at 125% scaling:

- The window opens on an empty folder and on a populated workspace, in both themes.
- Sending a request shows status, time, size and a highlighted body; a failure shows what went wrong and why.
- The palette lists commands with their shortcuts.
- Tree view, timeline, history, settings, snippet and variables dialogs render without clipped or overlapping text.

Checked by tests: lexers, JSON tree rows, bulk-edit parsing, size and duration formatting (`cargo test -p relay-desktop`).

Not yet covered by automation: pointer interaction (drag and drop, resize, context menus).
