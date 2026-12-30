# postrust

A Rust terminal HTTP workbench inspired by [ATAC](https://github.com/Julien-cpsn/ATAC), following [dbrust](https://github.com/nhanhoang1405/dbrust)'s application style: a startup form, consistently sized controls, visible focus, simple keyboard navigation, and mouse support.

## Run

Requires Rust 1.88 or newer and a terminal of at least **72 × 26** cells. **120 × 40** is recommended.

```sh
cargo run --release --locked
```

On x86-64 Linux with glibc 2.31 or newer, download the archive of a [tagged release](https://github.com/nhanhoang1405/postrust/releases), check it against its `.sha256` file, and put `postrust` on your `PATH`. No Rust is needed.

Install from GitHub with Rust:

```sh
cargo install --git https://github.com/nhanhoang1405/postrust --locked
postrust
```

Install locally:

```sh
cargo install --path . --locked
postrust
```

The current version is **0.4.0**. See [CHANGELOG.md](CHANGELOG.md) for release notes and [ROADMAP.md](ROADMAP.md) for plans, including what postrust will not do. The crate is not published to crates.io.

## Workspaces

Startup opens the workspace chooser:

1. **Create new:** enter a workspace name and optionally a file path. A blank path stores it in the platform config directory. Enter advances through the fields, then activates Create workspace.
2. **Workspaces:** choose an existing workspace with arrows and Enter, or click it.
3. **Open file:** enter an existing workspace JSON file path.

Tab / Shift+Tab moves focus. Click the method tabs or use F2 to cycle them. Creating a workspace never overwrites an existing file. Opening a missing or invalid file shows an error and stays in the chooser.

**F2 Workspaces** or **Ctrl+W** returns to the chooser from the workbench. Unsaved changes prompt Save / Discard / Cancel. Choosing another workspace changes its requests, collections, history, and environments together.

An explicit path can also be supplied:

```sh
postrust --workspace ./api-workspace.json
```

An existing file opens directly. A missing file opens the Create form with that path filled in, so creation remains explicit.

## Collection tree

The collection tab shows the workspace name and groups requests under expandable collection folders. Empty collections are retained.

| Control | Action |
| --- | --- |
| Up / Down | Navigate folders and requests |
| Left / Right | Collapse / expand a folder; Left on a request selects its parent |
| Enter / click a folder | Collapse / expand it |
| Enter / click a request | Open it for editing |
| **+ Collection ^G** / Ctrl+G | Create a collection. The button label shortens on narrow terminals. |
| **Rename F7** / F7 | Rename selected collection, including its requests |
| **Delete** / Delete | Delete selected request or collection, with confirmation |
| **+ Request ^N** / Ctrl+N | Create a request in the selected collection |
| Ctrl+D | Duplicate the current request in the selected collection |
| **Collection · move** | Pick another collection for the current request |

Dialogs support Tab, Shift+Tab, Enter, Esc, and clickable Apply / Cancel buttons. Deleting a collection explicitly shows the number of contained requests to be removed. Deleting all requests leaves a usable empty workspace.

The request editor includes a request name, a collection selector, method, URL, and Params / Headers / Body / Auth / Capture tabs. Alt+1/2/3/4/5 selects those tabs directly; F4 / Shift+F4 cycles them. Tab in the workbench visits only Collections, Method, URL, the active request editor, and Output; action buttons, name and collection fields remain clickable. Switching requests preserves drafts and undo history in memory, and each request shows its own last response. The 20 most recent responses are kept until you leave the workspace. Ctrl+S saves all workspace changes.

## Environments

Requests use `{{variable}}` for anything that differs between machines or servers. A workspace has one set of variables for **All environments**, and named environments such as Local or Staging that override only what differs.

The environment in use is shown above Send. **F9** or a click on it switches, which takes effect at once and is remembered on this machine only.

**F3 Environment** edits them. Each entry has two boxes with a JSON object:

| Box | Saved in | Seen by teammates |
| --- | --- | --- |
| **Team** | The workspace file | Yes |
| **Private** | Your config folder | Only the names, never the values |

```json
{
  "base_url": "http://localhost:8000",
  "page_size": 20
}
```

A teammate who opens the workspace sees `"token": null` in Private for each value they still have to fill in. Values can be text, numbers, `true` or `false`.

| Control in F3 | Action |
| --- | --- |
| Up / Down, click | Choose All environments or one environment |
| Tab / Shift+Tab | List → Team → Private → Apply & save → Cancel |
| Ctrl+G / F7 / Delete | Add / rename / delete an environment |
| Ctrl+P | Protect or unprotect the environment |
| Ctrl+S / Esc | Apply and save / discard the changes |

A **protected** environment is shown in red with `!`. Sending POST, PUT, PATCH or DELETE requests to it asks first, and Cancel is the default button.

A variable is looked up in this order: the environment in use (Private, then Team), All environments (Private, then Team), and the process environment. For example, launch with `API_TOKEN=... postrust`, then use `{{API_TOKEN}}` in Auth. Undefined variables prevent sending and show an error. Substitution is one pass; braces inside a variable's value stay literal. Variables work in URLs, query parameters, headers, bodies, and bearer auth.

## Sharing a workspace

The workspace file holds requests, collections, Team variables and the names of Private variables. It can be committed to git: create or move it into the repository, then open it with `postrust --workspace ./api.json`.

Private variables, history and the environment in use are stored in `private/<id>.json` in the config folder, where `<id>` is the `id` in the workspace file. Every checkout of the same workspace on one machine shares them. To give a copied workspace its own private data, delete the `id` line from the copy.

Saving checks requests for credentials that were typed in directly: the Auth token, passwords in URLs, and headers or parameters with names such as `Authorization`, `Cookie` or `api_key`. **Move to Private** replaces each one with a private variable of the environment in use. **Save anyway** keeps them and does not ask again until you leave the workspace. Request bodies and Team variables are not checked.

If a teammate's change arrives while the workspace is open, for example through `git pull`, saving asks whether to **Reload** the file and lose your unsaved changes, **Overwrite** it, or cancel. postrust does not merge; use git for that.

### Files from older versions

Files from 0.1 open normally, and nothing changes until you save. Every variable becomes Private first, so nothing leaks; move the harmless ones to Team in F3. Profiles from the earliest format become environments again. The original file is kept as `private/<id>.v1-backup.json` or `.v2-backup.json` in the config folder, because it can contain credentials.

Older versions of postrust cannot open the new format, so upgrade together with everyone who shares the workspace. If the old file was ever committed, its credentials remain in the git history and should be replaced.

## HTTP requests

Click Method or use arrows while it is focused to choose GET, POST, PUT, PATCH, DELETE, HEAD, or OPTIONS. Enter an absolute HTTP(S) URL.

- **Params:** one `key=value` per line. Keys and values are URL encoded; existing URL parameters and repeated keys are retained.
- **Headers:** one `Name: value` per line. New requests start with `accept: */*` and `Content-Type: application/json`. Blank lines and `#` comments are ignored in both Params and Headers.
- **Body:** raw multiline text. JSON Content-Type is supplied by default; change it in Headers for other body formats. URL-encoded form text works with the corresponding Content-Type. For file uploads, see [Uploading files](#uploading-files).
- **Auth:** a masked bearer token, optionally `{{token}}`. Other authentication headers can be entered in Headers; basic credentials can be supplied in the URL. A token in Auth replaces both, so only one `Authorization` header is ever sent; the status line says when that happens.

**F5 / Send F5** sends asynchronously. The UI stays responsive; Esc cancels an in-flight request. Responses show status, duration, size, indented JSON or text, and a separate Headers tab. Indentation never changes the data: key order, numbers and duplicate keys appear exactly as the server sent them. HTTP errors such as 400/500 and redirects remain inspectable. Redirects are not automatically followed. Requests time out after 30 seconds with a 10-second connection timeout; uploads and the rest of a long response get up to 5 minutes. TLS certificate verification is enabled.

The response panel shows up to **2 MiB** after decompression and labels longer responses as limited; the whole response can still be saved. Non-UTF-8 text uses replacement characters, and binary data is described instead of shown. The response viewer supports vertical and horizontal scrolling. **Ctrl+F** finds plain text in the body or headers on screen, ignoring case; Enter or Down goes to the next match, Shift+Enter or Up to the previous one. It searches the 2 MiB preview.

**History** / F8 shows the last 50 completed attempts, including network failures. A click or the arrows select an attempt and show its result; Enter restores it as a new request. History saves itself, and response bodies are not kept in it.

### Saving a response

**Ctrl+O** or **Save ^O** writes the response body to a file, byte for byte after decompression and without sending the request again. The dialog suggests a name from the server in the folder where postrust was started, or where you last saved. `~` works, and replacing an existing file asks first.

Responses longer than 2 MiB are received completely, up to **100 MiB**, into a private temporary file that disappears with the response. While that happens, Esc stops the transfer and keeps what has arrived. If any part is missing, the status line, the panel and the save dialog say `INCOMPLETE`. The three most recent large responses that are not on screen can be saved; older ones keep their preview only.

### Uploading files

Set `Content-Type: multipart/form-data` in Headers. The Body tab then holds one form field per line:

```text
title=Holiday photo
photo=@images/beach.png
report=@~/Documents/report.bin;type=application/pdf;filename=summary.pdf
```

`@` marks a file. Relative paths start at the folder of the workspace file, so they also work for teammates; `~` is your home folder. Quote a path that contains `;`, as in `@"a;b.txt"`. Start a value with `\@` for text that begins with `@`. A value that comes from a variable is always text, never a file. Blank lines and `#` comments are ignored.

Look at the file lines in workspaces from others before sending them, as they decide which of your files are uploaded. If the header has its own `boundary`, the body is sent exactly as written.

### Capturing values

The **Capture** tab copies values from a response into variables, so a login request can supply the token that other requests use. Write one rule per line:

```text
token = access_token
first_id = data.items[0].id
odd_name = data["a.b"]
next = header:Location
```

Captured values are saved in the Private variables of the environment the request was sent with, never in the workspace file. Rules run only when the status is 2xx. If a field is missing or `null`, the status line says `NOT CAPTURED` and the variable keeps its old value. Numbers keep their exact digits; objects and lists are stored as JSON. Values are read from the first 2 MiB; a longer JSON response cannot be captured from.

When a request needs a variable that is not set, the error names the request that captures it.

### curl

**Paste a curl command** into the URL field or the tree to create a new request in the selected collection; the open request is not changed. Browsers offer this as "Copy as cURL" (choose the bash form). Shell variables such as `$token` become `{{token}}`, and a Bearer header moves to the Auth tab. Form options (`-F`) become lines in the Body tab. Anything the request does not reproduce, such as `-k`, `-L` or `-d @file`, is listed in the status line.

**Ctrl+E** copies the open request as a curl command for Linux shells. If it uses private values, postrust asks which form to copy:

- **Without secrets** (the default) writes private values and typed credentials as shell variables such as `"$token"`. Credentials typed into the request body are not recognised.
- **With secrets** writes the complete command. Take care where you paste it.

## Keyboard and mouse

| Control | Action |
| --- | --- |
| Tab / Shift+Tab | Collections → Method → URL → Request editor → Output, or reverse |
| Enter / Space | Activate focused controls |
| F2 / Ctrl+W | Workspace chooser |
| F3 | Edit environments and variables |
| F9 | Choose the environment in use |
| Alt+1 / Alt+2 / Alt+3 / Alt+4 / Alt+5 | Params / Headers / Body / Auth / Capture; focus its editor |
| F4 / Shift+F4 | Next / previous request editor tab |
| F5 / Ctrl+Enter | Send request |
| F6 | Switch response body / headers |
| Ctrl+F | Find in the response |
| F7 | Rename selected collection |
| F8 | Switch Collections / History |
| Ctrl+G | New collection |
| Ctrl+N / Ctrl+D | New / duplicate request |
| Ctrl+E | Copy the request as a curl command |
| Ctrl+O | Save the response body to a file |
| Ctrl+S | Save workspace |
| Ctrl+C / Ctrl+V | Copy / paste |
| Ctrl+A | Select all text in editor or output |
| Shift+arrows | Select output text |
| Ctrl+Z / Ctrl+Y | Undo / redo text edits |
| Arrows / PageUp / PageDown | Move through response text |
| Ctrl/Alt+arrows in response | Scroll faster |
| Home / End in response | First / last response line |
| Esc | Cancel request, stop a long response, close dialog, or focus tree |
| F1 | Help |
| Ctrl+Q | Quit, with an unsaved-change prompt when needed |

Click controls, tree nodes, tabs, or text fields. Click text to position its cursor; drag text to select it. The wheel scrolls the panel under the pointer; Shift+wheel scrolls horizontally. Ctrl/Alt+wheel scrolls faster. The terminal must forward mouse events. Some terminals intercept Ctrl+Enter; use F5 instead.

Ctrl+C copies selected text, or the whole focused text field when nothing is selected. In the tree it copies the selected folder name or request URL. In the response viewer it copies the selected text, or the complete loaded body/headers document when nothing is selected. Drag over output text or use Shift+arrows to select; Ctrl+A selects the full document. Body and Headers have separate selection and scroll state. The output is read-only. Ctrl+C never quits. Ctrl+V pastes into the active editor, replacing a selection; single-line fields strip line breaks. Bracketed terminal paste also works. Replacing selected text records deletion and insertion separately, so undoing a replacement takes two Ctrl+Z presses.

Ctrl+C asks the terminal to write to its host clipboard using OSC 52. The terminal and any multiplexer in the session must allow OSC 52 writes. Use your terminal's paste shortcut, often Ctrl+Shift+V, to paste from its host clipboard, including over SSH. Ctrl+V reads the desktop clipboard where postrust runs and falls back to the text last copied in postrust if the desktop clipboard is unavailable. Set `POSTRUST_CLIPBOARD=internal` to limit Ctrl+C and Ctrl+V to postrust's internal clipboard.

## Local storage

New workspaces with automatic paths are stored under `~/.config/postrust/workspaces/` on Linux, respecting `XDG_CONFIG_HOME`, or the platform config directory elsewhere. The chooser remembers recently opened external paths. The previous `~/.config/postrust/workspace.json` is also discovered.

Ctrl+S saves requests, collections and environments. History and the environment in use are saved as they change. Saves use a temporary file and atomic replacement, with Unix mode **0600**. Invalid existing files are preserved. Private files are plain text and can contain credentials; they are not encrypted. Process environment values are resolved only when sending, so `{{API_TOKEN}}` stays a placeholder in saved requests.

See [ROADMAP.md](ROADMAP.md) for what is planned and what is deliberately left out.

Linux is verified with real terminal smoke tests. Desktop clipboard reads use arboard on Linux, macOS, and Windows. Native builds and terminal behavior on macOS and Windows have not yet been verified.

## Validate

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --locked
cargo build --release --locked
python3 scripts/smoke_tui.py
python3 scripts/smoke_workspaces.py
python3 scripts/smoke_sharing.py
python3 scripts/smoke_transfer.py
python3 scripts/smoke_files.py
```

Layout tests render controls at 72×26, 80×26, 100×30, 120×40, and 160×48, checking complete labels, aligned controls, and non-overlapping hit areas. Text screen captures are written to `target/ui-review/` for inspection.

The smoke tests use real Unix pseudo-terminals and isolated config directories, and can run at the same time. The HTTP test uses a local server to verify sending, auth, body, params, clipboard, Unicode, history and persistence. The workspace test creates and reopens two workspaces, checks environment isolation, and manages collections and requests through mouse and keyboard events. The sharing test upgrades a workspace that contains credentials and checks that none of them reach the shared file. The transfer test imports a curl command, captures a token, and runs the exported commands with the real `curl` to compare what the server receives. The files test saves a 6 MiB binary response, stops a transfer, and compares a form upload with the one that `curl` sends.

GitHub Actions runs these checks and verifies the declared Rust 1.88 minimum. Pushing a tag such as `v0.4.0` that matches the version in Cargo.toml builds a Linux binary and publishes a GitHub release. The package can be verified locally with `cargo package --locked`.

## Code layout

- `src/main.rs`: CLI, terminal lifecycle, workspace/workbench routing.
- `src/launcher.rs`: workspace creation, opening, discovery and recent list.
- `src/app/mod.rs`: workbench state, saving, and sending requests.
- `src/app/session.rs`: editors and responses kept per request.
- `src/app/environments.rs`: the F3 dialog.
- `src/app/credentials.rs`: moving typed credentials to private variables.
- `src/app/commands.rs`: curl import and copying, and saving responses.
- `src/app/tree.rs`, `dialog.rs`, `find.rs`, `input.rs`, `draw.rs`: collection tree, other dialogs, find bar, keyboard and mouse routing, and rendering.
- `src/ui.rs`: shared controls, styling, text editing and cursor mapping.
- `src/output.rs`: read-only response selection, searching, copying and scrolling.
- `src/model.rs`: the workspace and its collections, requests and environments.
- `src/store.rs`: workspace and private files, conflict detection and upgrades.
- `src/variables.rs`: variable lookup and substitution.
- `src/secrets.rs`: finding credentials typed into requests.
- `src/body.rs`: response previews and the temporary copies of long responses.
- `src/files.rs`: paths, suggested names and saving responses.
- `src/multipart.rs`: form uploads.
- `src/capture.rs`: rules that copy response values into variables.
- `src/curl.rs`: reading and writing curl commands.
- `src/http.rs`: request building, transport and response limits.
- `src/json.rs`: JSON indentation that leaves values untouched.
- `src/clipboard.rs`: terminal clipboard writes, desktop clipboard reads, and internal fallback.

Uses Ratatui, Crossterm, ratatui-textarea, reqwest/Tokio, serde, and arboard. Follows standard Cargo layout and Rustfmt/Clippy defaults, with layout and interaction conventions taken from the adjacent dbrust project.
