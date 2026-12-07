#!/usr/bin/env python3
"""Verify the public repository tree contains no Mojang files, generated blobs,
machine-specific paths, or leaked credentials.

Run directly or via `.githooks/pre-commit`:
    python3 tools/check_public_tree.py
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

FORBIDDEN_PREFIXES = (
    ".local/",
    "prepared/",
    "mods/",
    "mekanism-src/",
    "sunrise/",
    "scratch/",
    "target/",
)

FORBIDDEN_EXTENSIONS = {
    ".jar",
    ".class",
    ".smod",
    ".spack",
    ".mca",
    ".dat",
    ".pyc",
    ".pyo",
}

FORBIDDEN_FILENAMES = {
    "BRIEF.md",
    "IMPL-BRIEF.md",
    "PLAN.md",
    ".env",
    ".env.local",
}

SECRET_PATTERNS = [
    ("GitHub classic token", re.compile(r"\bgh[pousr]_[A-Za-z0-9]{20,}\b")),
    ("GitHub fine-grained token", re.compile(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b")),
    ("AWS access key", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
    ("Private key block", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
]

PRIVATE_PATH_PATTERNS = [
    ("absolute Linux home path", re.compile(r"""(?:^|[\s"'`(=:])/home/[a-zA-Z0-9._-]+/""")),
    ("absolute macOS user path", re.compile(r"""(?:^|[\s"'`(=:])/Users/[a-zA-Z0-9._-]+/""")),
    ("local worktree path", re.compile(r"sunrise-modports|sunrise-worktrees")),
    ("internal tool reference", re.compile(r"\b(?:cargo-slot|game-slot|port-worktree)\b")),
]

# Files allowed to mention internal patterns as rules or test fixtures.
SELF_EXEMPT = {
    "tools/check_public_tree.py",
}


def tracked_and_staged_files() -> list[tuple[str, bool]]:
    """Return `(rel_path, is_symlink)` for tracked files (or all non-ignored files before initial commit)."""
    git_dir = REPO / ".git"
    if git_dir.exists():
        res = subprocess.run(
            ["git", "-C", str(REPO), "ls-files", "-s"],
            capture_output=True,
            text=True,
            check=False,
        )
        if res.returncode == 0 and res.stdout.strip():
            out: list[tuple[str, bool]] = []
            for line in res.stdout.splitlines():
                meta, path = line.split("\t", 1)
                mode = meta.split(" ", 1)[0]
                out.append((path, mode == "120000"))
            return out

    # Fallback when working tree has not been staged yet: respect .gitignore via git ls-files --others.
    res = subprocess.run(
        ["git", "-C", str(REPO), "ls-files", "--cached", "--others", "--exclude-standard"],
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode == 0:
        out = []
        for path in res.stdout.splitlines():
            if not path:
                continue
            full = REPO / path
            out.append((path, full.is_symlink()))
        return out

    # Last-resort walk (without git).
    out = []
    for root, dirs, files in os.walk(REPO):
        dirs[:] = [d for d in dirs if d not in (".git", "sunrise", "target", "mods", "mekanism-src")]
        for f in files:
            full = Path(root) / f
            rel = full.relative_to(REPO).as_posix()
            out.append((rel, full.is_symlink()))
    return out


def main() -> int:
    errors: list[str] = []
    files = tracked_and_staged_files()

    for rel, is_symlink in files:
        if is_symlink:
            errors.append(f"{rel}: tracked symlinks are forbidden in the public tree")
            continue

        if any(rel.startswith(prefix) for prefix in FORBIDDEN_PREFIXES):
            errors.append(f"{rel}: forbidden generated/external directory in public tree")
            continue

        parts = rel.split("/")
        if "__pycache__" in parts:
            errors.append(f"{rel}: Python bytecode cache must not be tracked")
            continue

        name = parts[-1]
        if name in FORBIDDEN_FILENAMES:
            errors.append(f"{rel}: internal or sensitive filename must not be tracked")
            continue

        ext = Path(name).suffix.lower()
        if ext in FORBIDDEN_EXTENSIONS:
            errors.append(f"{rel}: forbidden binary/archive extension {ext!r}")
            continue

        if rel == "tools/devrun/Cargo.lock":
            errors.append(f"{rel}: devrun Cargo.lock is generated from Sunrise and must not be committed")
            continue

        full = REPO / rel
        if not full.is_file():
            continue

        if rel in SELF_EXEMPT:
            continue

        # Check UTF-8 text files for secrets and leaked local paths.
        try:
            raw = full.read_bytes()
        except OSError as exc:
            errors.append(f"{rel}: unreadable ({exc})")
            continue

        if b"\x00" in raw[:8192]:
            # Binary file (e.g. icon.png): allow PNG only.
            if ext != ".png":
                errors.append(f"{rel}: unexpected binary file in public tree")
            continue

        text = raw.decode("utf-8", errors="replace")
        for lineno, line in enumerate(text.splitlines(), 1):
            for label, pat in SECRET_PATTERNS:
                if pat.search(line):
                    errors.append(f"{rel}:{lineno}: potential {label} detected")
            for label, pat in PRIVATE_PATH_PATTERNS:
                if pat.search(line):
                    errors.append(f"{rel}:{lineno}: {label} ({line.strip()[:100]})")

    if errors:
        print(f"check_public_tree: FAILED ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors[:100]:
            print(f"  - {err}", file=sys.stderr)
        if len(errors) > 100:
            print(f"  ... and {len(errors) - 100} more", file=sys.stderr)
        return 1

    print(f"check_public_tree: OK ({len(files)} files checked)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
