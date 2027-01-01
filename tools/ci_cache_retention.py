# SPDX-License-Identifier: GPL-3.0-only
"""Report older Rust dependency caches only after a successful main build used their replacement."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
from datetime import datetime

REPOSITORY = "obliqueco/elaris"
GIB = 1024**3
JOBS = {
    "windows / Windows x64": "windows-x64-windows-Windows_NT-x64",
    "macos / macOS validation": "bridge-macos-macos-Darwin-arm64",
    "Check (ubuntu-26.04)": "check-Linux-x64",
    "Check (ubuntu-26.04-arm)": "check-Linux-arm64",
    "Browser tests": "browser-tests-Linux-x64",
    "Linux updater security tests (x86_64)": "linux-updater-Linux-x64",
    "Linux updater security tests (aarch64)": "linux-updater-Linux-arm64",
}


def api(endpoint: str, *options: str) -> bytes:
    return subprocess.check_output(
        ["gh", "api", "--hostname", "github.com", *options, f"repos/{REPOSITORY}/actions/{endpoint}"],
        timeout=30,
    )


def inventory() -> list[dict]:
    pages = json.loads(api("caches?per_page=100", "--paginate", "--slurp"))
    caches = [cache for page in pages for cache in page["actions_caches"]]
    ids = {cache["id"] for cache in caches}
    if not pages or len(ids) != len(caches) or any(page["total_count"] != len(ids) for page in pages):
        raise ValueError("Incomplete cache inventory")
    return caches


def exact_restore(job: dict) -> str | None:
    # rust-cache exposes only a boolean output. The restore log identifies the exact key.
    log = api(f"jobs/{int(job['id'])}/logs", "--allow-escape-sequences")
    matches = re.findall(rb'^\S+Z Restored from cache key "([\w-]+)" full match: true\.\r?$', log, re.MULTILINE)
    return matches[0].decode() if len(matches) == 1 else None


def timestamp(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def candidates(caches: list[dict], job: dict, *, restored_key: str | None = None) -> list[tuple[dict, dict]]:
    family = JOBS.get(job["name"])
    if not family or job["conclusion"] != "success":
        return []
    pattern = re.compile(rf"v0-rust-{family}-[0-9a-f]{{8}}-[0-9a-f]{{8}}")
    entries = [c for c in caches if c["ref"] == "refs/heads/main" and pattern.fullmatch(c["key"])]
    if len(entries) < 2:
        return []
    key = exact_restore(job) if restored_key is None else restored_key
    matches = [c for c in entries if c["key"] == key]
    if len(matches) != 1:
        return []
    keep = matches[0]
    started = timestamp(job["started_at"])
    if not keep["version"] or not timestamp(keep["created_at"]) < started <= timestamp(keep["last_accessed_at"]):
        return []
    # Only the dependency hash may change. Keep other toolchains and archive formats.
    prefix = keep["key"].rsplit("-", 1)[0]
    siblings = [
        c for c in entries
        if c["version"] == keep["version"] and c["key"].rsplit("-", 1)[0] == prefix and c != keep
    ]
    if any(timestamp(c["created_at"]) >= timestamp(keep["created_at"]) for c in siblings):
        return []
    return [(c, keep) for c in siblings if timestamp(c["last_accessed_at"]) < started]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int)
    parser.add_argument("--prune", help="Only remove previously reported old:replacement ID pairs")
    args = parser.parse_args()
    run = json.loads(api(f"runs/{args.run_id}"))
    if (run["head_repository"]["full_name"] != REPOSITORY or run["head_branch"] != "main"
            or run["path"] != ".github/workflows/ci.yml" or run["event"] != "push"
            or run["conclusion"] != "success" or run["run_attempt"] != 1):
        raise ValueError("Expected a successful main CI push")
    jobs = json.loads(api(f"runs/{args.run_id}/jobs?per_page=100"))["jobs"]
    caches = inventory()
    used = sum(c["size_in_bytes"] for c in caches)
    print(f"Repository cache usage is {used / GIB:.2f} GiB.")
    if used >= 8 * GIB:
        print("::warning::Repository cache usage has reached 8 GiB.")
    pairs = [(job, old, keep) for job in jobs for old, keep in candidates(caches, job)]
    approved = set(args.prune.split()) if args.prune else set()
    report = []
    saved = 0
    action = "Removed" if args.prune is not None else "Would remove"
    for job, old, keep in pairs:
        pair = f"{int(old['id'])}:{int(keep['id'])}"
        if args.prune is not None:
            # A newer sibling can appear during log lookup or between deletions.
            if pair not in approved or (old, keep) not in candidates(inventory(), job, restored_key=keep["key"]):
                continue
            api(f"caches/{int(old['id'])}", "--method", "DELETE")
        report.append(pair)
        saved += old["size_in_bytes"]
        print(f"- {action} `{old['key']}` ({old['size_in_bytes'] / 1024**2:.0f} MiB), keeping `{keep['key']}`.")
    print(f"{action} {len(report)} caches totaling {saved / GIB:.2f} GiB.")
    if report and args.prune is None and "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"candidates={' '.join(report)}", file=output)


if __name__ == "__main__":
    main()
