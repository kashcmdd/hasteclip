#!/usr/bin/env python3
"""Print the CHANGELOG.md section for one version (fails if missing)."""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHANGELOG = ROOT / "CHANGELOG.md"
VERSION_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")
MAX_BYTES = 32 * 1024


def main() -> int:
    if len(sys.argv) != 2 or not VERSION_RE.fullmatch(sys.argv[1]):
        print("usage: changelog_section.py <version>", file=sys.stderr)
        return 2
    version = sys.argv[1]
    try:
        lines = CHANGELOG.read_text(encoding="utf-8").splitlines()
    except OSError as exc:
        print(f"changelog: couldn't read {CHANGELOG}: {exc}", file=sys.stderr)
        return 1
    section: list[str] = []
    in_section = False
    for line in lines:
        if line.startswith("## "):
            if in_section:
                break
            heading = line[3:].strip().split(None, 1)[0]
            if heading == version:
                in_section = True
                section.append(line.rstrip())
            continue
        if in_section:
            section.append(line.rstrip())
    while section and not section[-1].strip():
        section.pop()
    if not in_section or len(section) < 2:
        print(f"changelog: CHANGELOG.md has no section for version {version}", file=sys.stderr)
        return 1
    text = "\n".join(section) + "\n"
    if len(text.encode("utf-8")) > MAX_BYTES:
        print(f"changelog: section for {version} is larger than {MAX_BYTES} bytes", file=sys.stderr)
        return 1
    sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
