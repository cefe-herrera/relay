# Desktop interface — specification

A compact, keyboard-first tool for developers. Flat surfaces, 1px borders, small radii, no shadows beyond popups, no gradients, no emoji. Colors and sizes come only from theme tokens.

## Layout
- Title bar (36px): logo, workspace switcher, command palette entry, environment switcher, window controls.
- Activity bar (44px): Collections, History, Environments, Search; Import and Settings at the bottom. Only sections that exist are shown.
- Sidebar (260px, resizable 180 to 520, collapsible): filter, tree with nested folders, context menus, inline rename, drag to move, dirty and favorite marks, method colors.
- Tabs: many, reorder by drag, dirty dot, pin, close / close others / close all, duplicate, reopen closed, restored on start.
- Request bar: method menu, URL with variable autocomplete, Send / Stop, Save, more.
- Editor tabs: Params, Auth, Headers, Body, Vars, Scripts, Settings.
- Response: summary line, Body / Headers / Cookies / Timeline / Raw; Pretty, Raw, Tree, Preview; below or beside the editor, resizable.
- Bottom panel: Console, Problems.
- Status bar (22px): workspace path, problem count, running requests, execution state, save state, version.

## Behaviour
- Every command is in the palette; common ones have shortcuts (see README).
- Nothing freezes while a request, a file operation or the keyring is busy.
- Unsaved work is never dropped without asking.
- Dark and light themes; custom themes from TOML.
