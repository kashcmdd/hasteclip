#!/usr/bin/env python3
"""Check signed NitroClip update pointer expiry dates and warn when due.

Used by the scheduled pointer-reminder workflow and locally:

    python3 scripts/check_pointer_expiry.py --warn-days 7

Exits 0 when every published pointer is comfortably in the future, 1 when any
is expired or within the warning window, and 2 on a fetch/parse error.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import sys
import time
import urllib.error
import urllib.request

POINTERS = [
    "stable",
    "beta",
    "stable-linux",
    "stable-macos",
    "beta-linux",
    "beta-macos",
]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--warn-days", type=float, default=7.0)
    parser.add_argument(
        "--base",
        default="https://nitrocmd.app/updates",
        help="base URL holding signed pointers",
    )
    parser.add_argument("--now", help="override current UTC time (RFC 3339), for tests")
    args = parser.parse_args()
    base = args.base.rstrip("/")
    now = dt.datetime.now(dt.timezone.utc)
    if args.now:
        try:
            now = dt.datetime.fromisoformat(args.now.replace("Z", "+00:00"))
        except ValueError:
            print(f"pointer-expiry: invalid --now value: {args.now!r}", file=sys.stderr)
            return 2
    due = False
    errors = False
    found = 0
    for name in POINTERS:
        url = f"{base}/{name}.json?t={int(time.time() * 1000)}"
        request = urllib.request.Request(
            url,
            headers={"User-Agent": "NitroClip-pointer-expiry/1.0", "Cache-Control": "no-cache"},
        )
        try:
            with urllib.request.urlopen(request, timeout=20) as response:
                data = json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            if exc.code == 404:
                continue
            print(f"pointer-expiry: {name}: HTTP {exc.code}", file=sys.stderr)
            errors = True
            continue
        except (urllib.error.URLError, TimeoutError, ValueError) as exc:
            print(f"pointer-expiry: {name}: {exc}", file=sys.stderr)
            errors = True
            continue
        if not isinstance(data, dict) or not isinstance(data.get("expires_at"), str):
            print(f"pointer-expiry: {name}: missing expires_at", file=sys.stderr)
            errors = True
            continue
        try:
            expires = dt.datetime.fromisoformat(data["expires_at"].replace("Z", "+00:00"))
        except ValueError:
            print(f"pointer-expiry: {name}: invalid expires_at {data['expires_at']!r}", file=sys.stderr)
            errors = True
            continue
        found += 1
        days = (expires - now).total_seconds() / 86400.0
        version = data.get("version", "?")
        state = "OK"
        if days <= 0:
            state = "EXPIRED"
            due = True
        elif days <= args.warn_days:
            state = "DUE"
            due = True
        print(f"{name}: v{version} expires {data['expires_at']} ({days:.1f} days left) [{state}]")
    if errors and found == 0:
        return 2
    if due:
        print(f"pointer-expiry: refresh pointers due (warn within {args.warn_days:g} days): scripts/channel-pointer.sh refresh <stable|beta> --deploy")
        return 1
    if errors:
        return 2
    if found == 0:
        print("pointer-expiry: no signed pointers found", file=sys.stderr)
        return 2
    print(f"pointer-expiry: all {found} published pointer(s) are outside the {args.warn_days:g}-day warning window")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
