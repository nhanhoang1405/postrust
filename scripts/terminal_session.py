"""Runs the debug build in a pseudo-terminal for smoke tests (Unix, stdlib only)."""
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import subprocess
import termios
import time
from terminal_screen import Screen

root = Path(__file__).resolve().parent.parent

class Session:
    def __init__(self, config, *arguments, environment=None):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        self.process = subprocess.Popen([str(root / "target/debug/postrust"), *map(str, arguments)], stdin=slave, stdout=slave, stderr=slave,
            env={**os.environ, "TERM": "xterm-256color", "POSTRUST_CLIPBOARD": "internal", "NO_PROXY": "127.0.0.1", "XDG_CONFIG_HOME": str(config), **(environment or {})}, start_new_session=True)
        os.close(slave)
        self.screen = Screen()

    def send(self, data):
        os.write(self.master, data)

    def paste(self, text):
        self.send(b"\x1b[200~" + text.encode() + b"\x1b[201~")

    def pump(self, timeout=0.1):
        ready, _, _ = select.select([self.master], [], [], timeout)
        if ready:
            try:
                chunk = os.read(self.master, 65536)
            except OSError:
                return
            self.screen.feed(chunk)
            if b"\x1b[6n" in chunk:
                self.send(b"\x1b[1;1R")

    def wait(self, text):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            self.pump()
            if text in self.screen.text:
                return
            if self.process.poll() is not None:
                break
        raise AssertionError(f"Missing {text!r}:\n{self.screen.text}")

    def settle(self):
        deadline=time.monotonic()+0.3
        while time.monotonic()<deadline:
            ready,_,_=select.select([self.master],[],[],0.03)
            if not ready:
                return
            self.pump(0)

    def wait_absent(self,text):
        deadline=time.monotonic()+8
        while time.monotonic()<deadline:
            self.pump()
            if text not in self.screen.text:
                self.settle()
                return
        raise AssertionError(f"Still showing {text!r}:\n{self.screen.text}")

    def click(self, text, last=False):
        """Clicks the first match, or the last one for buttons below text that names them."""
        self.wait(text)
        self.settle()
        lines = list(enumerate(self.screen.text.splitlines()))
        for y, line in reversed(lines) if last else lines:
            if text in line:
                x = line.index(text) + 1
                self.send(f"\x1b[<0;{x};{y+1}M\x1b[<0;{x};{y+1}m".encode())
                return
        raise AssertionError(f"Missing mouse target {text!r}:\n{self.screen.text}")

    def click_list_item(self, title, index):
        self.wait(title)
        for y,line in enumerate(self.screen.text.splitlines()):
            if title in line:
                x=line.index(title)
                self.send(f"\x1b[<0;{x+1};{y+2+index}M\x1b[<0;{x+1};{y+2+index}m".encode())
                return

    def save_snapshot(self, name):
        self.settle()
        directory = root / "target/ui-review"
        directory.mkdir(parents=True, exist_ok=True)
        (directory / name).write_text(self.screen.text)

    def close(self):
        if self.process.poll() is None:
            os.killpg(self.process.pid, signal.SIGTERM)
            self.process.wait(timeout=5)
        os.close(self.master)

    def quit(self):
        """Saves with Ctrl+S, quits with Ctrl+Q and checks the exit status."""
        self.send(b"\x13")
        self.settle()
        self.send(b"\x11")
        self.process.wait(timeout=5)
        assert self.process.returncode == 0, self.process.returncode
