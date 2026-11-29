#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
"""Generate third-party-licenses/: the notices for every dependency Sommerfeld ships.

Covers the Rust crates compiled into the CLI and the desktop app (normal
dependencies of both Cargo workspaces, on every platform) and the npm
packages bundled into the app's frontend (production dependencies). Each
entry has the name, version, declared licence, source, and the licence and
notice files the package ships, verbatim. The bundled nec2c keeps its own
licence (third_party/nec2c, GPL-3.0-or-later, in LICENSES/).

Never edit the output by hand. Run after dependencies change:

    python scripts/licenses/generate.py          # rewrite
    python scripts/licenses/generate.py --check  # fail if out of date (CI)

Needs the crate sources downloaded (`cargo fetch`, done by any build) and
app/node_modules installed (`npm ci` in app/).
"""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "third-party-licenses"
WORKSPACES = [ROOT / "Cargo.toml", ROOT / "app" / "src-tauri" / "Cargo.toml"]
NOTICE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)([-._].*)?$", re.I)


def notice_files(directory: Path) -> list[Path]:
    """Licence and notice files at the top of a package, in a stable order."""
    if not directory.is_dir():
        return []
    return sorted(
        (p for p in directory.iterdir() if p.is_file() and NOTICE_FILE.match(p.name)),
        key=lambda p: p.name.lower(),
    )


def read_text(path: Path) -> str:
    text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n")
    return text.strip() + "\n"


def rust_packages() -> dict[tuple[str, str], dict]:
    """Every crate reachable through normal dependencies from either workspace."""
    found: dict[tuple[str, str], dict] = {}
    for manifest in WORKSPACES:
        # Every platform's sources, so the output is the same on every OS.
        subprocess.run(["cargo", "fetch", "--locked", "--manifest-path", str(manifest)], check=True, capture_output=True)
        meta = json.loads(
            subprocess.run(
                ["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", str(manifest)],
                check=True,
                capture_output=True,
                encoding="utf-8",
            ).stdout
        )
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        members = set(meta["workspace_members"])
        seen = set()
        stack = list(members)
        while stack:
            pid = stack.pop()
            if pid in seen:
                continue
            seen.add(pid)
            for dep in nodes[pid]["deps"]:
                # Only what ends up in the binaries: no build scripts' or tests' dependencies.
                if any(k["kind"] is None for k in dep["dep_kinds"]):
                    stack.append(dep["pkg"])
        for pid in seen - members:
            p = packages[pid]
            if p["source"] is None:
                continue  # a path dependency inside this repository
            key = (p["name"], p["version"])
            directory = Path(p["manifest_path"]).parent
            files = notice_files(directory)
            if p.get("license_file"):
                lf = directory / p["license_file"]
                if lf.is_file() and lf not in files:
                    files.append(lf)
            found[key] = {
                "name": p["name"],
                "version": p["version"],
                "license": p.get("license") or "see the licence file",
                "source": p.get("repository") or f"https://crates.io/crates/{p['name']}",
                "files": files,
            }
    return found


def npm_packages() -> dict[tuple[str, str], dict]:
    """The production npm packages of the frontend (from the lock file)."""
    app = ROOT / "app"
    lock = json.loads((app / "package-lock.json").read_text(encoding="utf-8"))
    found: dict[tuple[str, str], dict] = {}
    for path, info in lock.get("packages", {}).items():
        # Optional packages are platform-specific builds (they differ per OS).
        if not path or info.get("dev") or info.get("devOptional") or info.get("optional") or info.get("link"):
            continue
        directory = app / path
        name = path.split("node_modules/")[-1]
        meta = {}
        if (directory / "package.json").is_file():
            meta = json.loads((directory / "package.json").read_text(encoding="utf-8"))
        lic = meta.get("license") or info.get("license") or "see the licence file"
        if isinstance(lic, dict):
            lic = lic.get("type", "see the licence file")
        repo = meta.get("repository")
        if isinstance(repo, dict):
            repo = repo.get("url")
        found[(name, info.get("version", "?"))] = {
            "name": name,
            "version": info.get("version", "?"),
            "license": lic,
            "source": repo or f"https://www.npmjs.com/package/{name}",
            "files": notice_files(directory),
        }
    return found


def render(title: str, intro: str, packages: dict[tuple[str, str], dict]) -> str:
    out = [f"# {title}", "", intro, ""]
    for key in sorted(packages, key=lambda k: (k[0].lower(), k[1])):
        p = packages[key]
        out += [
            "=" * 78,
            f"{p['name']} {p['version']}",
            f"License: {p['license']}",
            f"Source: {p['source']}",
            "=" * 78,
            "",
        ]
        if not p["files"]:
            out += ["(The package ships no licence file; its declared licence is above.)", ""]
        for f in p["files"]:
            out += [f"--- {f.name} ---", "", read_text(f)]
    return "\n".join(out).rstrip("\n") + "\n"


def generate() -> dict[str, str]:
    rust = rust_packages()
    npm = npm_packages()
    readme = (
        "# Third-party licences\n\n"
        "Sommerfeld includes software written by others. Their licences and notices are here,\n"
        "generated by `scripts/licenses/generate.py`; never edit these files by hand.\n\n"
        f"- `rust.txt`: {len(rust)} Rust crates compiled into the app and the command-line tool.\n"
        f"- `npm.txt`: {len(npm)} JavaScript packages in the app's window.\n"
        "- nec2c, the bundled NEC-2 engine, is GPL-3.0-or-later; its source is in\n"
        "  `third_party/nec2c/` of the Sommerfeld repository and the licence text is in `LICENSES/`.\n"
    )
    return {
        "README.md": readme,
        "rust.txt": render(
            "Rust crates",
            "Compiled into the Sommerfeld app and the sommerfeld command-line tool.",
            rust,
        ),
        "npm.txt": render(
            "JavaScript packages",
            "Bundled into the Sommerfeld app's window.",
            npm,
        ),
    }


def main() -> int:
    files = generate()
    if "--check" in sys.argv:
        stale = [n for n, text in files.items() if not (OUT / n).is_file() or (OUT / n).read_text(encoding="utf-8") != text]
        if stale:
            print(f"third-party-licenses/ is out of date ({', '.join(stale)}): run python scripts/licenses/generate.py")
            return 1
        print("third-party-licenses/ is current")
        return 0
    OUT.mkdir(exist_ok=True)
    for name, text in files.items():
        with open(OUT / name, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    print(f"wrote {OUT} ({', '.join(f'{n}: {len(t) // 1024} KiB' for n, t in files.items())})")
    return 0


if __name__ == "__main__":
    os.chdir(ROOT)
    sys.exit(main())
