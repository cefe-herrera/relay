# 1. GPUI, vendored from helda

**Status:** accepted

**Context.** The interface must be native, GPU-drawn, with no WebView. GPUI is
the toolkit that fits, but it has no stable release: it is published as
snapshots (`gpui-pre`) whose API moves between versions, and it lacks a text
editor component. The sibling project helda already carries a working stack
for Windows: GPUI `0.3.14` with a ledger of patches, plus `gpui-base` (the
input and code editor from longbridge/gpui-kit) pinned to a commit that
compiles against exactly that snapshot.

**Decision.** Copy helda's `vendor/` folders for GPUI and `gpui-base` and pin
them through `[patch.crates-io]`. From `gpui-base` use only what helda itself
uses: the single-line input, the code editor and the theme tokens they read.
Every other control (buttons, menus, tabs, tables, tree, dialogs, palette) is
built in `relay-ui` on plain GPUI elements.

**Consequences.**
- The build is reproducible and known to work on Windows.
- `gpui-component` (the full kit) is not a dependency; Relay owns its look.
- Updating GPUI means copying helda's next snapshot, or replaying
  `vendor/PATCHES.md` ourselves.
- The repository carries about 20 MB of third-party source.
