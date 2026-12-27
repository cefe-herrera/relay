<img src="assets/app-icon/relay.png" alt="" width="72" align="right">

# Relay

**A native API client for developers.** Fast, local-first, keyboard-driven, and built so your requests live in Git next to your code.

No Electron. No WebView. No account. No telemetry.

![Relay sending a request and showing the JSON response](docs/images/main.png)

Relay is written in Rust. The interface is drawn on the GPU with [GPUI](https://www.gpui.rs), the toolkit behind the Zed editor. Requests go through `reqwest` over `rustls`.

> **Status: 1.0.0, the first release.** Relay is developed and tested on Windows 11. It sends real requests and saves real files, but it is young: see [What is not built yet](#what-is-not-built-yet) before relying on it.

## Contents

- [Why Relay](#why-relay)
- [Features](#features)
- [Install](#install)
- [Quick start](#quick-start)
- [How requests are stored](#how-requests-are-stored)
- [Variables and secrets](#variables-and-secrets)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Privacy and security](#privacy-and-security)
- [What is not built yet](#what-is-not-built-yet)
- [Development](#development)
- [License](#license)

## Why Relay

- **Your requests are plain files.** Each request is a `.http` file inside a `.relay/` folder in your project. You review them in pull requests, merge them like code, and can read them without Relay.
- **It starts quickly and stays small.** One 21 MB executable. The window is up in about 0.4 seconds and uses about 50 MB of memory when idle ([how this was measured](#measured)).
- **It works offline and asks for nothing.** No sign-up, no cloud sync, no usage tracking.
- **Secrets never touch your repository.** Tokens and passwords are kept in the operating system's credential store. Files only hold their names.

## Features

### Sending requests

- Any HTTP method, including custom ones. HTTP/1.1 and HTTP/2.
- Bodies: JSON, XML, plain text, JavaScript, HTML, form-urlencoded, multipart with files, or a file as the whole body.
- Auth: Bearer, Basic and API key, set per request or inherited from the folder, collection or workspace.
- Cancel a running request. Timeouts per request, with a global default.
- Redirects are followed one hop at a time, and each hop is shown in the timeline.
- gzip, brotli, deflate and zstd responses are decoded. Cookies and a proxy are optional.
- TLS certificates are verified by default.

### Reading responses

- Status, time, size and content type at a glance.
- Body as highlighted text, as raw text, or as a collapsible JSON tree where you can copy a value or its path.
- Headers, cookies, a timeline of the exchange, and the raw request and response.
- Images are shown. Large responses are streamed to a temporary file instead of filling memory, and can be saved to disk.
- HTML and JavaScript from a server are shown as text. They are never run.

### Organizing work

- Collections and nested folders in a sidebar tree, with filtering, favorites, rename, duplicate, and drag to move.
- Tabs with unsaved-change markers, pinning, reordering and reopen-closed. Your session is restored on the next start.
- Environments (for example `local`, `staging`) switched from the title bar.
- History of every request you send, stored on your computer with secrets masked.
- A command palette (`Ctrl+K`), quick open (`Ctrl+P`) and search across all requests (`Ctrl+Shift+F`).

![The command palette](docs/images/palette.png)

### Import and export

- **Import** cURL commands, Postman collections and environments (v2.x), and OpenAPI 3 or Swagger 2 documents (JSON or YAML). You can also paste a cURL command straight into the URL bar.
- **Generate code** for the current request: cURL, Rust, Java HttpClient, Spring WebClient, JavaScript fetch, Axios, Python requests, Go.

### Appearance

Dark and light themes are built in. Custom themes are TOML files you drop in a folder. The response can sit below or beside the editor.

![Light theme with the response beside the editor, shown as a JSON tree](docs/images/light.png)

## Install

### Windows installer

Download `relay-setup-<version>.exe` from the [releases page](https://github.com/cefe-herrera/relay/releases) and run it.

- It installs for the current user only and does not ask for administrator rights.
- It adds a Start menu entry. A desktop shortcut and adding `relay` to your `PATH` are optional.
- The installer is not code-signed yet, so Windows SmartScreen may warn before running it. Choose **More info**, then **Run anyway**.
- Uninstall from **Settings → Apps**. Your workspaces, history, settings and stored secrets are left in place.

### Build from source

**You need**

- [Rust](https://rustup.rs). The exact version (1.95) is pinned in `rust-toolchain.toml` and `rustup` installs it for you.
- A C compiler, for the bundled SQLite.
  - **Windows:** Visual Studio Build Tools with the "Desktop development with C++" workload.
  - **Linux:** `gcc` plus the packages GPUI needs (`libxkbcommon`, `libwayland`, `libx11`, `libxcb`, Vulkan drivers).
  - **macOS:** Xcode command line tools.

**Build**

```sh
git clone https://github.com/cefe-herrera/relay.git
cd relay
cargo build --release -p relay-desktop
```

The first build takes several minutes. The result is a single file with fonts and icons embedded:

- Windows: `target\release\relay.exe`
- Linux and macOS: `target/release/relay`

Copy it anywhere and run it.

> Linux and macOS builds have not been tested yet. The code has no Windows-only parts, so they are expected to work; please open an issue if they do not.

## Quick start

1. **Run Relay.**

   ```sh
   relay                    # reopens the last workspace
   relay path/to/project    # opens that folder as a workspace
   ```

2. **Send something.** Type a URL in the bar and press `Ctrl+Enter`. No workspace is needed for this.

3. **Open a workspace** to keep your requests. Click **Open folder** in the sidebar and choose your project's folder. Relay creates a `.relay/` folder inside it.

4. **Save the request** with `Ctrl+S`, give it a name, and it appears in the tree as a `.http` file.

5. **Add an environment.** Open the Environments section in the left bar, create `local`, and add a variable such as `base_url = http://localhost:8080`. Now `{{base_url}}/users` works in any request.

6. **Commit `.relay/`** with the rest of your project.

Coming from another tool? Use the import button in the sidebar and paste a cURL command, a Postman collection or an OpenAPI document.

## How requests are stored

```
your-project/
└── .relay/
    ├── workspace.toml              name, shared variables, default auth
    ├── environments/
    │   └── local.toml              variables, and the names of secrets
    └── collections/
        └── Customers API/
            ├── folder.toml         optional: auth and variables for this folder
            ├── list-customers.http
            └── create-customer.http
```

A request file looks like this:

```http
### Create customer
POST {{base_url}}/customers
Content-Type: application/json
Authorization: Bearer {{secret:api_token}}

{
    "name": "Ada Lovelace",
    "email": "ada@example.com"
}
```

This is the same `.http` format that JetBrains IDEs and the VS Code REST Client read, so the files are useful outside Relay too. Anything that format has no place for is kept in `# @...` comment lines that other tools ignore.

Relay is careful with these files:

- Saving writes to a temporary file and renames it, so a crash cannot leave a half-written request.
- If a file changed on disk since Relay read it (a `git pull`, another editor), Relay tells you instead of overwriting it.
- Changes made outside Relay are picked up while it is running.

Data that should not be shared is kept out of the workspace:

| What | Where |
| --- | --- |
| Requests, folders, environments | `<workspace>/.relay/` (commit this) |
| Secret values | The OS credential store, under the service name `relay` |
| History, settings, open tabs, recent workspaces | `relay.db` in the data folder (`%LOCALAPPDATA%\Relay` on Windows). Set `RELAY_HOME` to use another folder. |
| Custom themes | `themes/*.toml` in the data folder |

## Variables and secrets

| You write | You get |
| --- | --- |
| `{{name}}` | The value of a variable |
| `{{secret:name}}` | A secret from the OS credential store |
| `{{$uuid}}` | A new random UUID |
| `{{$timestamp}}` | The current time in seconds since 1970 |
| `{{$isoTimestamp}}` | The current time as ISO 8601 |
| `{{$randomInt}}` | A random integer from 0 to 1000 |

Variables work in the URL, parameters, headers, body and auth fields. Typing `{{` in the URL bar suggests the names available.

When the same name is defined in more than one place, the closest one wins:

**request → folder → collection → environment → workspace → global**

If a variable has no value, Relay does not send the request and tells you which one is missing.

**Secrets** are added in an environment's editor. The environment file stores only the secret's name. The value goes to Windows Credential Manager, macOS Keychain or the Linux Secret Service. A teammate who clones the repository gets the names and enters their own values.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| `Ctrl+Enter` | Send the request |
| `Esc` | Close the open menu or dialog, or cancel a running request |
| `Ctrl+K` | Command palette |
| `Ctrl+P` | Go to a request by name |
| `Ctrl+N` | New request in the workspace |
| `Ctrl+T` | New tab |
| `Ctrl+S` | Save |
| `Ctrl+D` | Duplicate |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+L` | Focus the URL |
| `Ctrl+B` | Show or hide the sidebar |
| `Ctrl+J` | Show or hide the bottom panel |
| `Ctrl+F` | Filter the sidebar, or find inside an editor |
| `Ctrl+Shift+F` | Search all requests |
| `Alt+Shift+F` | Format the JSON body |
| `Ctrl+,` | Settings |

Every action is also in the command palette.

## Privacy and security

- **No telemetry.** Relay makes no network request you did not ask for.
- **No account, no cloud.** Everything is on your disk.
- **Secrets are masked** in history, the console, error messages and generated code snippets.
- **Imports are read, never run.** A cURL command is parsed as text; shell syntax such as `$(...)` or backticks is treated as plain characters.
- **Nothing from a server is executed.** HTML and JavaScript responses are displayed as text.
- **TLS verification is on by default.** Turning it off is an explicit setting, globally or per request.

One thing to know: if you type a token directly into a request's Auth tab, it is saved in that request's file like any other field. Use `{{secret:name}}` there to keep it out of the repository. The Auth tab reminds you of this.

## What is not built yet

| Area | Today |
| --- | --- |
| Scripts | Pre-request and post-response scripts can be written and are saved, but Relay does not run them. |
| Tests and assertions | Not available; they depend on scripts. |
| Command-line runner | Not available. |
| WebSocket, SSE, gRPC, GraphQL | HTTP only. |
| OAuth 2, AWS signatures, digest auth | Bearer, Basic and API key only. |
| Client certificates, custom CA bundles | Not available; TLS uses the system's trusted roots. |
| HAR and Bruno import, Postman export | Not available. |
| HTML preview | HTML is shown as highlighted text. |
| Mock servers, extensions | Not available. |
| Code signing and automatic updates | The Windows installer is unsigned, and Relay does not update itself. |
| Linux and macOS packages | Build from source. |
| Linux and macOS | Expected to build; untested. |

The [roadmap](docs/roadmap/roadmap.md) has more detail.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p relay-desktop
```

Relay is a Cargo workspace. The core has no dependency on the interface, so each part can be tested on its own:

| Crate | What it does |
| --- | --- |
| `relay-domain` | Types and interfaces. No I/O. |
| `relay-variables` | Resolves `{{variables}}`. |
| `relay-http` | Sends requests. |
| `relay-workspace` | Reads and writes `.relay/`. |
| `relay-storage` | History and settings in SQLite. |
| `relay-secrets` | The OS credential store. |
| `relay-importers`, `relay-exporters` | cURL, Postman and OpenAPI in; code snippets out. |
| `relay-core` | Ties the above together. No interface code. |
| `relay-theme`, `relay-ui` | Colors and sizes; interface controls. |
| `apps/desktop` | The application window. |

To build the Windows installer (needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

It writes `target\installer\relay-setup-<version>.exe` and a `.sha256` file next to it.

Useful while working on the interface:

- `relay --shot out.png` draws the window to an image and exits.
- `RELAY_LOG=debug` prints logs to the terminal.
- `RELAY_HOME=some/folder` keeps test runs away from your real settings and history.

More to read:

- [Architecture overview](docs/architecture/overview.md)
- [Design decisions](docs/adr/)
- [Feature specifications](docs/specifications/)
- [AGENTS.md](AGENTS.md), the rules for contributors and coding agents

### Measured

Release build on one Windows 11 machine, three runs, with a six-request workspace:

| | |
| --- | --- |
| Window visible after launch | 0.33 to 0.40 s (1.7 s on the very first launch after building) |
| Memory when idle | 49 MB working set, 37 MB private |
| Executable size | 21 MB |

These are observations from one machine. Nothing has been profiled or tuned yet.

## License

Relay is licensed under Apache-2.0.

It includes third-party code and assets: a GPUI snapshot and `gpui-base` (Apache-2.0), the Geist and JetBrains Mono fonts (SIL OFL 1.1) and Lucide icons (ISC). See [vendor/README.md](vendor/README.md).
