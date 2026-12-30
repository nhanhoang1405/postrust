# Roadmap

postrust is a terminal HTTP client for small teams working on Linux. Workspaces are plain files that can be committed to git and shared, without sharing credentials.

All milestones below up to 0.4.0 are built. See [CHANGELOG.md](CHANGELOG.md) for details.

## 0.1.1: fixes

- Response JSON is shown exactly as sent.
- Each request keeps its own response and undo history while the app is open.
- Saving over a file that changed on disk asks first: Reload, Overwrite or Cancel.
- Only one `Authorization` header is sent. Deleting a collection no longer moves the editor.

## 0.2.0: shareable workspaces

- A committable workspace file, and a private file in the config folder for secrets and history.
- Shared variables with overrides per environment, and a quick environment switcher.
- Protected environments ask before sending requests that change data.
- History saves itself.
- Find in responses.
- Prebuilt Linux binaries for tagged releases.

## 0.3.0: less copying

- Capture values from responses into private variables.
- Paste a curl command to create a request. Copy a request as curl, without secrets by default.

## 0.4.0: files

- Save a response to a file, byte for byte, without sending the request again.
- Multipart form uploads.

## Not now

Sending from the command line, Postman and OpenAPI import, JSON filtering, syntax colours, response comparison, publishing to crates.io, and macOS or Windows support.

## Won't do

Scripting, OAuth login flows, WebSocket, gRPC, cloud sync, plugins and automatic cookie handling. Leaving these out keeps the app small and predictable.
