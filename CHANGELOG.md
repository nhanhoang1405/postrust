# Changelog

## 0.4.0 — 2026-12-30

- Save a response to a file with Ctrl+O, byte for byte and without sending the request again.
- Receive long responses completely, up to 100 MiB, while still showing a 2 MiB preview. Esc stops the transfer and keeps what has arrived.
- Describe binary responses instead of showing unreadable characters.
- Upload files and form fields with `Content-Type: multipart/form-data`, including in curl commands.
- Say that a response has no body instead of asking to send the request.

## 0.3.0 — 2026-12-30

- Capture values from response bodies and headers into private variables with the new Capture tab (Alt+5).
- Paste a curl command into the URL field or the tree to create a request. Options that are not supported are listed.
- Copy a request as curl with Ctrl+E, without secrets by default.
- Name the request that captures a variable when that variable is missing.
- Add a mouse button for find.

Version 0.2.0 cannot open workspaces that contain capture rules.

## 0.2.0 — 2026-12-30

Workspaces can now be committed and shared. This changes the file format: older versions cannot open files saved by this one, so upgrade together with everyone who shares a workspace.

- Keep secrets, history and the environment in use in a private file in the config folder. The workspace file lists only the names of private variables.
- Add named environments that override variables shared by all environments. F9 switches; F3 edits Team and Private values.
- Protect an environment to be asked before POST, PUT, PATCH and DELETE requests.
- Warn before saving credentials typed into requests, and move them to private variables.
- Find text in responses with Ctrl+F.
- Save history on its own. Sending a request no longer marks the workspace as unsaved.
- Select history entries with a click and restore them with Enter; a click used to restore at once.
- Accept numbers, `true` and `false` as variable values.
- Upgrade older files on the first save, with all variables private and a private backup of the original.
- Build a Linux binary for each tagged release.

## 0.1.1 — 2026-12-30

- Show response JSON exactly as the server sent it. Keys were sorted, large numbers rounded and duplicate keys dropped.
- Ask before saving over a workspace file that changed on disk, instead of silently replacing it.
- Keep each request's own response and undo history when switching between requests.
- Send one `Authorization` header when both the Auth tab and the Headers tab or URL provide one.
- Keep the request being edited on screen when another collection is deleted.
- Save normally when an interrupted save left a temporary file behind.

## 0.1.0 — 2026-11-11

Initial release of postrust, a terminal HTTP workbench inspired by ATAC and dbrust.

- Create and open independent workspaces, with recent workspace discovery.
- Organize requests in expandable collection trees; create, rename and delete collections and move requests between them.
- Keep one environment per workspace, with `{{variable}}` substitution and process environment fallback.
- Send HTTP(S) requests asynchronously with query parameters, headers, raw bodies and bearer authentication.
- Inspect response status, timing, size, headers and formatted JSON or text, with a bounded 2 MiB preview.
- Navigate using the mouse, Tab and arrows; switch request tabs with Alt+1–4 or F4. Toolbar controls have aligned borders and symmetric label padding.
- Select and copy response text; use Ctrl+C/Ctrl+V with desktop or internal clipboard support.
- Save request history and workspace data with private Unix file permissions; migrate older workspace files with a backup.

The initial release does not include Postman import/export, multipart uploads, cookie management, OAuth flows, scripts, WebSocket or binary downloads. See README.md for controls and platform notes.
