#!/usr/bin/env python3
"""Upgrade an old workspace that contains credentials, then use protection and find in a real PTY."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading
from terminal_session import Session

received = []


class Handler(BaseHTTPRequestHandler):
    def respond(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        received.append((self.command, self.headers["Authorization"]))
        # Key order, a large number and trailing zeros must reach the screen unchanged.
        payload = b'{"zeta":1.10,"alpha":12345678901234567890123,"needle":"one needle"}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    do_GET = do_DELETE = respond

    def log_message(self, *_):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with tempfile.TemporaryDirectory(prefix="postrust-sharing-") as folder:
    repository = Path(folder, "repository")
    repository.mkdir()
    workspace = repository / "api.json"
    old = json.dumps({
        "version": 2, "name": "Old API", "collections": ["Users"],
        "requests": [{"name": "Remove user", "collection": "Users", "method": "DELETE",
                      "url": "{{base_url}}/users/1", "headers": "", "bearer": "typed-SECRET"}],
        "environment": {"base_url": f"http://127.0.0.1:{server.server_port}", "key": "variable-SECRET"},
        "history": [{"request": {"name": "Old", "bearer": "history-SECRET"}, "outcome": "200 OK"}],
    })
    workspace.write_text(old)
    config = Path(folder, "config")
    session = Session(config, "--workspace", workspace)
    try:
        session.wait("Upgraded: all variables are private")
        assert workspace.read_text() == old, "opening must not change the file"
        session.send(b"\x13")
        session.wait("Credentials in requests")
        session.wait("Remove user: Auth token")
        assert "SECRET" not in session.screen.text
        session.save_snapshot("credentials-120x40.txt")
        session.click("Move to Private")
        session.wait_absent("Credentials in requests")
        session.wait("Saved ")
        for file in repository.iterdir():
            assert "SECRET" not in file.read_text(), file
        backups = list(Path(config, "postrust/private").glob("*.v2-backup.json"))
        assert [backup.read_text() for backup in backups] == [old]

        # Protect the environment, then check that DELETE asks and that Enter does not confirm.
        session.click("F3 Environment")
        session.click("Protect ^P")
        session.wait("Unprotect ^P")
        session.click("Apply & save")
        session.wait_absent("Apply & save")
        session.wait("! Local")
        session.send(b"\x1b[15~")
        session.wait("Send this to Local?")
        session.save_snapshot("protected-120x40.txt")
        session.send(b"\r")
        session.wait_absent("Send this to Local?")
        assert received == []
        session.send(b"\x1b[15~")
        session.wait("Send this to Local?")
        session.send(b"s")
        session.wait("12345678901234567890123")
        assert received == [("DELETE", "Bearer typed-SECRET")], received
        text = session.screen.text
        assert text.index('"zeta": 1.10') < text.index('"alpha"')

        session.send(b"\x06needle")  # Ctrl+F
        session.wait("1/2")
        session.send(b"\r")
        session.wait("2/2")
        session.save_snapshot("find-120x40.txt")
        session.send(b"\x1b")
        session.wait_absent("Find:")

        # Sending is not an edit, so quitting does not ask anything.
        session.send(b"\x11")
        session.process.wait(timeout=5)
        assert session.process.returncode == 0
        for file in repository.iterdir():
            assert "SECRET" not in file.read_text(), file
        print("PASS: upgrade without leaking credentials, private backup, move typed credentials, protected send, exact JSON, find, quit without a prompt")
    finally:
        session.close()
        server.shutdown()
