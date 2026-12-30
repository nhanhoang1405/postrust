#!/usr/bin/env python3
"""Save large and binary responses exactly, and upload the same form as the real curl."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import tempfile
import threading
from terminal_session import Session

large = random.Random(1).randbytes(6 * 1024 * 1024 + 123)
requests = []
release = threading.Event()


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append((self.path, None, None))
        self.send_response(200)
        self.send_header("Content-Type", "application/zip")
        self.send_header("Content-Disposition", 'attachment; filename="../report 1.zip"')
        self.send_header("Content-Length", str(len(large)))
        self.end_headers()
        if self.path == "/slow":
            self.wfile.write(large[: 3 * 1024 * 1024])
            release.wait(20)
            return
        self.wfile.write(large)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        kind, boundary = re.fullmatch(r"(multipart/form-data); boundary=(\S+)", self.headers["Content-Type"]).groups()
        assert len(self.headers.get_all("Content-Type")) == 1
        requests.append((self.path, kind, body.replace(boundary.encode(), b"BOUNDARY")))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *_):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with tempfile.TemporaryDirectory(prefix="postrust-files-") as folder:
    folder = Path(folder)
    base = f"http://127.0.0.1:{server.server_port}"
    (folder / "photo ä.png").write_bytes(large[:50_000])
    workspace = folder / "api.json"
    form = {"name": "Upload", "collection": "API", "method": "POST", "url": f"{base}/upload",
            "headers": "Content-Type: multipart/form-data", "body": "title=It's 世 \nat=\\@me\nphoto=@photo ä.png"}
    download = {"collection": "API", "method": "GET", "headers": "", "body": ""}
    workspace.write_text(json.dumps({
        "version": 3, "id": "files", "name": "Files", "collections": ["API"], "shared": {},
        "environments": [{"name": "Local", "variables": {}}],
        "requests": [{**download, "name": "Download", "url": f"{base}/large"}, form,
                     {**download, "name": "Slow", "url": f"{base}/slow"}],
    }))
    session = Session(folder / "config", "--workspace", workspace)
    try:
        session.wait("Request tree")
        session.send(b"\x1b[15~")
        session.wait("preview limited to 2 MiB")
        session.wait("Binary response: application/zip, 6.0 MiB")

        def save_as(path):
            session.click("Save ^O")
            session.wait("Save response as")
            session.send(b"\x01")  # Ctrl+A
            session.paste(str(path))

        session.click("Save ^O")
        session.wait("report 1.zip")
        session.save_snapshot("save-response-120x40.txt")
        session.send(b"\x1b")
        session.wait_absent("Save response as")
        target = folder / "copy.zip"
        save_as(target)
        session.send(b"\r")
        session.wait("Saved 6.0 MiB to")
        assert target.read_bytes() == large
        target.write_bytes(b"precious")
        save_as(target)
        session.send(b"\r")
        session.wait("Replace this file?")
        session.send(b"\r")  # Cancel is the default
        session.wait("Save response as")
        assert target.read_bytes() == b"precious"
        session.send(b"\r")
        session.wait("Replace this file?")
        session.send(b"r")
        session.wait_absent("Replace this file?")
        assert target.read_bytes() == large
        assert len(requests) == 1, "saving must not send again"

        session.click("POST Upload")
        session.send(b"\x1b3")
        session.wait("Body · form")
        session.send(b"\x1b[15~")
        session.wait("204 No Content")
        session.wait("The response has no body.")
        path, kind, body = requests[-1]
        assert b'name="title"\r\n\r\nIt\'s \xe4\xb8\x96 \r\n' in body, body[:400]
        assert b'name="at"\r\n\r\n@me\r\n' in body and large[:50_000] in body
        assert 'filename="photo ä.png"\r\nContent-Type: image/png'.encode() in body
        session.send(b"\x05")  # Ctrl+E: nothing to hide, so it copies at once
        session.wait("as curl, it contains no secrets")
        session.send(b"\x0e")  # Ctrl+N
        session.send(b"\x1b3\x16\x13")  # paste into Body, save
        session.wait("Saved ")
        command = json.loads(workspace.read_text())["requests"][-1]["body"]
        assert "--form-string" in command and "-F 'photo=@" in command, command
        if shutil.which("curl"):
            result = subprocess.run(["sh", "-c", command], env={**os.environ, "NO_PROXY": "127.0.0.1"},
                                    capture_output=True, timeout=10)
            assert result.returncode == 0, (command, result.stderr)
            theirs = requests[-1]
            # Both sides choose their own number of dashes for the boundary.
            assert theirs == (path, kind, body), (theirs[2][:600], body[:600])
        else:
            print("curl is not installed; skipped running the exported command")

        session.click("GET Slow")
        session.send(b"\x1b[15~")
        session.wait("Receiving 3 MiB")
        session.wait("Esc keeps what has arrived")
        session.send(b"\x1b")
        session.wait("INCOMPLETE: stopped")
        partial = folder / "partial"
        save_as(partial)
        session.wait("INCOMPLETE: only 3 MiB can be saved")
        session.send(b"\r")
        session.wait("Saved 3 MiB")
        assert partial.read_bytes() == large[: 3 * 1024 * 1024]
        leftovers = [entry.name for entry in folder.iterdir() if entry.name.startswith(".postrust")]
        assert not leftovers, leftovers
        session.quit()
        print("PASS: exact 6 MiB binary save without a second request, replace confirmation, stopped transfer, form upload equal to curl")
    finally:
        release.set()
        session.close()
        server.shutdown()
