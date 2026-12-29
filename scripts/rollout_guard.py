#!/usr/bin/env python3
"""Decide rollout changes for signed NitroClip channel pointers.

Reads the current pointer files in the `updates` worktree and the aggregated
opt-in update health summary, then writes revised pointer JSON files (seq + 1,
new expiry, new rollout) for the ones that should change. channel-pointer.sh
signs and publishes them.

Rules:
- If a version has enough launch reports and its failure rate is above the
  threshold, halve its rollout (minimum 1%) to pause the rollout.
- If no failure threshold is exceeded and the pointer is older than the soak
  period, step the rollout up toward 100% (1, 5, 10, 25, 50, 100).
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import shutil
import sys
from pathlib import Path

LADDER = [1, 5, 10, 25, 50, 100]


def die(message: str) -> "NoReturn":
    print(f"rollout-guard: {message}", file=sys.stderr)
    raise SystemExit(1)


def parse_time(value: object) -> dt.datetime | None:
    if not isinstance(value, str) or not value:
        return None
    try:
        return dt.datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None


def load_health(path: Path) -> dict[tuple[str, str, str], dict]:
    try:
        data = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as exc:
        die(f"couldn't read update health summary: {exc}")
    rows = data.get("versions") if isinstance(data, dict) else data
    if not isinstance(rows, list):
        die("health summary has no versions list")
    out: dict[tuple[str, str, str], dict] = {}
    for row in rows:
        if not isinstance(row, dict):
            continue
        version = row.get("version")
        channel = row.get("channel")
        platform = row.get("platform")
        if all(isinstance(x, str) for x in (version, channel, platform)):
            out[(version, channel, platform)] = row
    return out


def next_ladder(rollout: int) -> int:
    for step in LADDER:
        if step > rollout:
            return step
    return min(100, max(rollout + 1, rollout * 2))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--updates", required=True, type=Path)
    parser.add_argument("--channel", required=True, choices=("stable", "beta"))
    parser.add_argument("--health", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--max-failure-rate", type=float, default=5.0)
    parser.add_argument("--min-reports", type=int, default=10)
    parser.add_argument("--min-failures", type=int, default=3)
    parser.add_argument("--soak-hours", type=float, default=24.0)
    parser.add_argument("--expires-days", type=int, default=21)
    parser.add_argument("--now", help="override current UTC time for tests (RFC 3339)")
    args = parser.parse_args()
    if not (0 <= args.max_failure_rate <= 100):
        die("--max-failure-rate must be from 0 to 100")
    if args.min_reports < 1:
        die("--min-reports must be at least 1")
    if args.min_failures < 1:
        die("--min-failures must be at least 1")
    if args.soak_hours <= 0:
        die("--soak-hours must be positive")
    if args.expires_days < 1:
        die("--expires-days must be positive")
    now = parse_time(args.now) if args.now else dt.datetime.now(dt.timezone.utc)
    if now is None:
        die("--now is not a valid RFC 3339 time")
    health = load_health(args.health)
    out = args.out
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)

    channel = args.channel
    files = [("windows", f"{channel}.json"), ("linux", f"{channel}-linux.json"), ("macos", f"{channel}-macos.json")]
    lines: list[str] = []
    for platform, name in files:
        path = args.updates / name
        if not path.is_file():
            continue
        try:
            pointer = json.loads(path.read_text())
        except (OSError, json.JSONDecodeError) as exc:
            die(f"couln't read {name}: {exc}")
        if not isinstance(pointer, dict):
            continue
        version = str(pointer.get("version") or "")
        rollout_raw = pointer.get("rollout", 100)
        try:
            rollout = max(1, min(100, int(rollout_raw)))
        except (TypeError, ValueError):
            rollout = 100
        row = health.get((version, channel, platform))
        if row is None:
            # Older health summaries might omit platform; match version+channel.
            row = next((r for (v, c, _), r in health.items() if v == version and c == channel), None)
        try:
            started = max(0, int((row or {}).get("launch_started") or 0))
            failed = max(0, int((row or {}).get("launch_failed") or 0))
            healthy = max(0, int((row or {}).get("healthy") or 0))
        except (TypeError, ValueError):
            started, failed, healthy = 0, 0, 0
        failure_rate = round(failed * 100.0 / started, 1) if started > 0 else 0.0
        created = parse_time(pointer.get("created_at"))
        age_hours = (now - created).total_seconds() / 3600.0 if created else 0.0
        verdict = None
        new_rollout = rollout
        reason = ""
        if started >= args.min_reports and failure_rate > args.max_failure_rate and failed < args.min_failures:
            print(
                f"rollout-guard: warning: {name} v{version} has a {failure_rate}% failure rate but only {failed} failed launches (minimum {args.min_failures}); not acting yet",
                file=sys.stderr,
            )
        elif started >= args.min_reports and failure_rate > args.max_failure_rate:
            if rollout > 1:
                new_rollout = max(1, rollout // 2)
                reason = f"failure rate {failure_rate}% above {args.max_failure_rate}% ({failed}/{started} launches, at least {args.min_failures} failures)"
            else:
                print(
                    f"rollout-guard: warning: {name} v{version} is already at 1% rollout with a {failure_rate}% failure rate; consider revoking and rolling back",
                    file=sys.stderr,
                )
        elif age_hours >= args.soak_hours and rollout < 100 and failure_rate <= args.max_failure_rate and (started >= args.min_reports or failed == 0):
            new_rollout = next_ladder(rollout)
            reason = f"soaked {age_hours:.1f}h, failure rate {failure_rate}% over {started} launches ({healthy} healthy)"
        if new_rollout != rollout:
            updated = dict(pointer)
            updated["seq"] = int(pointer.get("seq") or 0) + 1
            updated["rollout"] = new_rollout
            updated["created_at"] = now.strftime("%Y-%m-%dT%H:%M:%SZ")
            updated["expires_at"] = (now + dt.timedelta(days=args.expires_days)).strftime("%Y-%m-%dT%H:%M:%SZ")
            (out / name).write_text(json.dumps(updated, sort_keys=True, separators=(",", ":")))
            lines.append(f"{name}\t{channel}\t{platform}\t{version}\t{rollout}\t{new_rollout}\t{reason}")
    if lines:
        print("\n".join(lines))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
