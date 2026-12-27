# Desktop interface — design

- `relay-theme`: `Palette` (colors), scale modules (`space`, `radius`, `text`, `layout`, `duration`), `Theme::dark / light / from_toml`.
- `relay-ui`: stateless builders (`button`, `icon_button`, `field`, `code_editor`, `checkbox`, `strip_tab`, `segment`, `menu_panel`, `popup_frame`, `empty_state`, `scroll_thumb`, `spinner`) and the Lucide icon set. `Icon` wraps GPUI's `svg` so icons take the surrounding text color.
- `apps/desktop`:
  - `app.rs`: `RelayApp` state and actions (ADR 5).
  - `tab.rs`: `RequestTab`, `Field`, `CodeField`, `KvTable`, `AuthForm`.
  - `overlays.rs`: the command registry (`COMMANDS`), palette, dialogs.
  - `views/`: shell, sidebar, request editor. `response.rs`: response viewer and JSON tree.
  - `highlight.rs`: small lexers for JSON, JavaScript, markup and HTTP, plus `{{variable}}` overlay, plugged into the editor.
- Text editing (single-line inputs and the code editor with line numbers, folding, search, undo) is `gpui-base` (ADR 1).
- Long lists use `uniform_list`. Resizing is done with drag state on the root, and persisted.
- Keys: bindings live in the `Relay` context on the root, which always keeps focus somewhere. Escape and arrow keys are captured before inputs when an overlay is open.
