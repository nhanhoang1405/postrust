#!/usr/bin/env python3
"""Exercise workspace onboarding, collection management and environment isolation in a real PTY."""
import json
from pathlib import Path
import tempfile
from terminal_session import Session

with tempfile.TemporaryDirectory(prefix="postrust-workspaces-") as config:
    session = Session(config)
    try:
        session.wait("Workspace name")
        session.save_snapshot("launcher-120x40.txt")
        session.paste("Alpha")
        session.send(b"\r\r\r")
        session.wait("No request selected")
        assert "Choose a collection" not in session.screen.text
        session.click("F3 Environment")
        session.wait("Apply & save")
        session.send(b"\t\x01")  # Team box, select all
        session.paste(json.dumps({"base_url": "https://alpha.example"}))
        session.click("Private · only this machine")
        session.send(b"\x01")
        session.paste(json.dumps({"token": "alpha-only"}))
        session.wait("alpha-only")
        session.save_snapshot("environments-120x40.txt")
        session.click("Apply & save")
        session.wait("Saved ")
        session.click("+ Coll ^G")
        session.wait("New collection name")
        session.paste("Users")
        session.send(b"\r")
        session.wait("Users (0)")
        session.wait("Unsaved")
        assert "Saved " not in session.screen.text
        session.click("+ Request ^N")
        session.wait("Request name")
        session.paste("List users")
        session.send(b"\t")
        session.wait("List users")
        session.send(b"\x07")  # Ctrl+G
        session.wait("New collection name")
        session.paste("Health")
        session.send(b"\r")
        session.wait("Health (0)")
        session.click("Collection · move")
        session.wait("Move request to collection")
        session.click_list_item("Move request to collection",2)
        session.click("Apply")
        session.wait("Health (1)")
        session.send(b"\x1b[18~")  # F7 rename collection selected by current request
        session.wait("Rename collection")
        session.paste("Status")
        session.send(b"\r")
        session.wait("Status (1)")
        # Collapsing and expanding a folder must hide and reveal its request.
        session.click("Status (1)")
        session.pump()
        session.click("Status (1)")
        session.wait("GET List users")
        session.save_snapshot("tree-120x40.txt")
        session.send(b"\x13")
        session.wait("Saved ")
        session.wait_absent("Unsaved")
        alpha = Path(config, "postrust/workspaces/alpha.json")
        data = json.loads(alpha.read_text())
        assert data["requests"][0]["collection"] == "Status", data
        assert "Users" in data["collections"] and "Status" in data["collections"]
        assert data["environments"][0]["variables"] == {"base_url": "https://alpha.example"}, data
        assert data["environments"][0]["private"] == ["token"], data
        assert "alpha-only" not in alpha.read_text()
        private = Path(config, f"postrust/private/{data['id']}.json")
        assert json.loads(private.read_text())["environments"]["Local"]["token"] == "alpha-only"
        assert private.stat().st_mode & 0o777 == 0o600
        session.click("F2 Workspaces")
        session.wait("Enter a workspace")
        session.click("Create new")
        session.wait("Workspace name")
        session.send(b"\x01")
        session.paste("Beta")
        session.send(b"\r\r\r")
        session.wait("No request selected")
        session.click("F3 Environment")
        session.wait("Apply & save")
        assert "alpha-only" not in session.screen.text, session.screen.text
        session.send(b"\t\x01")
        session.paste(json.dumps({"token": "beta-only"}))
        session.send(b"\x13")
        session.wait("Saved ")
        beta = Path(config, "postrust/workspaces/beta.json")
        assert json.loads(beta.read_text())["environments"][0]["variables"]["token"] == "beta-only"
        session.send(b"\x1b[12~")  # F2 workspace chooser
        session.wait("Enter a workspace")
        session.click("Alpha")
        session.wait("Status (1)")
        session.click("F3 Environment")
        session.wait("alpha-only")
        assert "beta-only" not in session.screen.text
        session.send(b"\x1b")
        session.wait_absent("Apply & save")
        session.wait("Request tree")
        # Deleting a collection shows an explicit confirmation and preserves other collections.
        session.click("Status (1)")
        session.click("Delete")
        session.wait("Delete collection Status?")
        session.click("Cancel")
        session.wait("Status (1)")
        session.click("Delete")
        session.wait("Delete collection Status?")
        session.send(b"\r")
        session.wait("No request selected")
        session.send(b"\x13\x11")
        session.process.wait(timeout=5)
        assert session.process.returncode == 0
        data = json.loads(alpha.read_text())
        assert "Status" not in data["collections"]
        assert "Users" in data["collections"]
        assert data["requests"] == []
        assert data["environments"][0]["private"] == ["token"], data
        print("PASS: workspace chooser, create/reopen two workspaces, isolated environments, collection tree expand/collapse, create/rename/move/delete, mouse dialogs, empty folders, persistence, clean quit")
    finally:
        session.close()
