#!/usr/bin/env python3
"""Import a curl command, capture a token, and check exported commands with the real curl."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
from terminal_session import Session

received = []


class Handler(BaseHTTPRequestHandler):
    def respond(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        # Headers that each client adds on its own are not part of the request.
        ignored = {"host", "user-agent", "accept-encoding", "content-length", "connection"}
        headers = sorted((k.lower(), v) for k, v in self.headers.items() if k.lower() not in ignored)
        received.append((self.command, self.path, headers, body))
        payload = json.dumps({"access_token": "SECRET it's", "count": len(received)}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    do_GET = do_POST = do_PUT = respond

    def log_message(self, *_):
        pass


def copied(session, label, note):
    """Copies with the dialog button and returns the text sent to the terminal clipboard."""
    session.send(b"\x05")  # Ctrl+E
    session.wait("Copy as curl")
    session.click(label, last=True)
    session.wait(note)
    # The clipboard is internal here, so paste it into a request body to read it.
    session.send(b"\x1b3\x01\x16\x13")  # Body, select all, paste, save
    session.wait("Saved ")
    body = json.loads(workspace.read_text())["requests"][-1]["body"]
    session.send(b"\x1a\x1a")  # undo the replacement
    session.settle()
    return body


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with tempfile.TemporaryDirectory(prefix="postrust-transfer-") as folder:
    base = f"http://127.0.0.1:{server.server_port}"
    workspace = Path(folder, "api.json")
    workspace.write_text(json.dumps({
        "version": 3, "id": "transfer", "name": "Transfer", "collections": ["API"],
        "shared": {"variables": {"base_url": base}},
        "environments": [{"name": "Local", "variables": {}}],
        "requests": [{"name": "Login", "collection": "API", "method": "POST", "url": "{{base_url}}/login",
                      "headers": "", "body": "{}", "captures": "token = access_token"}],
    }))
    session = Session(Path(folder, "config"), "--workspace", workspace)
    try:
        session.wait("Request tree")
        session.send(b"\x1b[15~")
        session.wait("Captured token")
        assert "SECRET" not in workspace.read_text()

        command = (
            "curl -X PUT \"$base_url/items/1?existing=a%20b\" \\\n"
            "  -H 'Content-Type: text/plain' -H \"X-Note: it's; ok\" \\\n"
            "  -H \"Authorization: Bearer $token\" -L \\\n"
            "  --data-raw $'line 1\\nit\\'s \"two\" \\u4e16 $HOME'"
        )
        session.paste(command)
        session.wait("left out: -L")
        session.wait("PUT ")
        session.send(b"\x1b1")  # Params
        session.paste("q=x &y+ä\nempty=")
        session.save_snapshot("curl-import-120x40.txt")
        session.send(b"\x1b[15~")
        session.wait('"count": 2')
        sent = received[1]
        assert sent[0] == "PUT" and sent[1].startswith("/items/1?existing=a%20b&q=x+%26y%2B%C3%A4"), sent
        assert ("authorization", "Bearer SECRET it's") in sent[2], sent
        assert sent[3].decode() == "line 1\nit's \"two\" 世 $HOME", sent

        safe = copied(session, "Without secrets", "as curl, without secrets")
        full = copied(session, "With secrets", "as curl, with secrets")
        assert "SECRET" not in safe and re.search(r'"\$token"', safe), safe
        assert "SECRET" in full, full
        assert workspace.read_text().count("SECRET") <= 1  # only the pasted test body
        if shutil.which("curl"):
            for text, extra in [(safe, {"token": "SECRET it's"}), (full, {})]:
                result = subprocess.run(["sh", "-c", text], env={**os.environ, "NO_PROXY": "127.0.0.1", **extra},
                                        capture_output=True, timeout=10)
                assert result.returncode == 0, (text, result.stderr)
                assert received[-1] == sent, f"{text}\n{received[-1]}\n{sent}"
        else:
            print("curl is not installed; skipped running the exported commands")
        print("PASS: capture into a private variable, curl import with left-out options, exported commands equal to the sent request, secrets hidden by default")
    finally:
        session.close()
        server.shutdown()
