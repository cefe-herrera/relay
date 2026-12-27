# Third-party code and assets

## Vendored crates

Everything in this folder was copied from the sibling project **helda**
(`herdr-app/vendor`, Apache-2.0), which maintains a patched GPUI stack.
`PATCHES.md` is helda's ledger of those patches (marked `HERDR:` in code).

| Path | What | License |
| --- | --- | --- |
| `gpui-pre`, `gpui-pre-windows`, `gpui-pre-linux`, `gpui-pre-macos`, `gpui-pre-apple`, `gpui-pre-wgpu` | GPUI `0.3.14` snapshot published from Zed, with helda's patches | Apache-2.0 |
| `gpui-kit/crates/base` | `gpui-base` from longbridge/gpui-kit at `832cfdc0`: the text input and code editor Relay uses | Apache-2.0 |
| `zed-xim`, `xim-ctext` | X11 input method support for the Linux backend | MIT |

Changes made in Relay:

- `gpui-kit/Cargo.toml`: `crates/fps` removed from the workspace member list,
  because only `crates/base` is carried here.
- `rustfmt.toml` added so `cargo fmt --all` leaves vendored code as it is.

Nothing else differs from helda's copy. To update, copy the folders again and
reapply the two changes above.

## Assets (in `/assets`)

| Path | What | License |
| --- | --- | --- |
| `fonts/Geist.ttf` | Geist, the interface font | SIL OFL 1.1 (`fonts/OFL.txt`) |
| `fonts/JetBrainsMono-*.ttf` | JetBrains Mono, the code font | SIL OFL 1.1 (`fonts/OFL-JetBrainsMono.txt`) |
| `icons/*.svg` | Lucide icons | ISC (`icons/LICENSE-lucide.txt`) |
| `app-icon/relay.*` | The Relay icon, drawn for this project (`make.py` regenerates the PNG and ICO) | Apache-2.0, with the project |
