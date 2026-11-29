#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
"""Write a channel's update feed for the in-app updater (spec section 9.6).

The feed is Tauri's static updater JSON, published as an asset of the
`update-feed` release (`<channel>.json`). Its `notes` carry the notes of the
channel's recent releases as a JSON list, so the app can show everything
between the installed version and the new one without another request.

usage: update_feed.py --channel nightly --version 0.1.0-nightly.20261129.3
                      --tag v0.1.0-nightly.20261129.3 --repo owner/name
                      --assets DIR --notes this-release.md --out nightly.json

Also renames the assets in DIR the way GitHub stores them (spaces become
dots), so the URLs in the feed match.
"""

import argparse
import datetime
import json
import os
import re
import sys
import urllib.parse
import urllib.request
from pathlib import Path

# Updater artifacts per Tauri platform key: the file and its .sig next to it.
PLATFORMS = {
    "windows-x86_64": re.compile(r"_x64-setup\.exe$"),
    "darwin-aarch64": re.compile(r"\.app\.tar\.gz$"),
    "linux-x86_64": re.compile(r"_amd64\.AppImage$"),
}
RECENT = 20


def recent_notes(repo: str, channel: str, version: str, body: str) -> list[dict]:
    """This release's notes, then the channel's previous ones (newest first)."""
    notes = [{"version": version, "date": datetime.date.today().isoformat(), "body": body}]
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    req = urllib.request.Request(
        f"https://api.github.com/repos/{repo}/releases?per_page=100",
        headers={"Accept": "application/vnd.github+json", **({"Authorization": f"Bearer {token}"} if token else {})},
    )
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            releases = json.load(r)
    except Exception as e:  # The feed still works without older notes.
        print(f"warning: no earlier release notes ({e})", file=sys.stderr)
        return notes
    for rel in releases:
        tag = rel.get("tag_name", "")
        if rel.get("draft") or not tag.startswith("v") or tag == f"v{version}":
            continue
        nightly = "-nightly." in tag
        if (channel == "nightly") != nightly:
            continue
        notes.append({"version": tag[1:], "date": (rel.get("published_at") or "")[:10] or None, "body": rel.get("body") or ""})
        if len(notes) >= RECENT:
            break
    return notes


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--channel", required=True, choices=["nightly", "stable"])
    ap.add_argument("--version", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--assets", required=True, type=Path)
    ap.add_argument("--notes", type=Path)
    ap.add_argument("--out", required=True, type=Path)
    a = ap.parse_args()

    # GitHub stores "Sommerfeld Nightly_x.exe" as "Sommerfeld.Nightly_x.exe".
    for f in list(a.assets.iterdir()):
        if " " in f.name:
            f.rename(f.with_name(f.name.replace(" ", ".")))

    platforms = {}
    for key, pattern in PLATFORMS.items():
        hits = [f for f in a.assets.iterdir() if pattern.search(f.name)]
        if len(hits) != 1:
            print(f"error: expected one {key} updater artifact, found {[h.name for h in hits]}", file=sys.stderr)
            return 1
        sig = hits[0].with_name(hits[0].name + ".sig")
        if not sig.is_file():
            print(f"error: {hits[0].name} has no signature (.sig); is TAURI_SIGNING_PRIVATE_KEY set?", file=sys.stderr)
            return 1
        platforms[key] = {
            "signature": sig.read_text(encoding="utf-8").strip(),
            "url": f"https://github.com/{a.repo}/releases/download/{a.tag}/{urllib.parse.quote(hits[0].name)}",
        }

    body = a.notes.read_text(encoding="utf-8") if a.notes and a.notes.is_file() else ""
    feed = {
        "version": a.version,
        "notes": json.dumps(recent_notes(a.repo, a.channel, a.version, body)),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    a.out.write_text(json.dumps(feed, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {a.out}: {a.channel} {a.version} for {', '.join(platforms)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
