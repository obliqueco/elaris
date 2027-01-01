# SPDX-License-Identifier: GPL-3.0-only
"""Check cache space and report older Rust caches after a successful main build used their replacement."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from datetime import datetime, timedelta

REPOSITORY = "obliqueco/elaris"
GIB = 1024**3
CACHE_LIMIT = 8 * GIB
JOBS = {
    "windows / Windows x64": "windows-x64-windows-Windows_NT-x64",
    "macos / macOS validation": "bridge-macos-macos-Darwin-arm64",
    "Check (ubuntu-26.04)": "check-Linux-x64",
    "Check (ubuntu-26.04-arm)": "check-Linux-arm64",
    "Browser tests": "browser-tests-Linux-x64",
    "Linux updater security tests (x86_64)": "linux-updater-Linux-x64",
    "Linux updater security tests (aarch64)": "linux-updater-Linux-arm64",
}
PATH_JOBS = {
    "windows / Windows x64": "windows-Windows-X64",
    "macos / macOS validation": "macos-macOS-ARM64",
    "Check (ubuntu-26.04)": "check-Linux-X64",
    "Check (ubuntu-26.04-arm)": "check-Linux-ARM64",
    "Browser tests": "browser-tests-Linux-X64",
}


def api(endpoint: str, *options: str, repository: str = REPOSITORY) -> bytes:
    return subprocess.check_output(
        ["gh", "api", "--hostname", "github.com", *options, f"repos/{repository}/actions/{endpoint}"],
        timeout=30,
    )


def inventory(repository: str = REPOSITORY) -> list[dict]:
    pages = json.loads(api("caches?per_page=100", "--paginate", "--slurp", repository=repository))
    if not isinstance(pages, list) or not pages:
        raise ValueError("Missing cache inventory")
    caches = []
    for page in pages:
        if not isinstance(page, dict) or not isinstance(page.get("actions_caches"), list):
            raise ValueError("Invalid cache page")
        caches.extend(page["actions_caches"])
    if any(type(page.get("total_count")) is not int or page["total_count"] != len(caches) for page in pages):
        raise ValueError("Incomplete cache inventory")
    ids = set()
    for cache in caches:
        if not isinstance(cache, dict) or type(cache.get("id")) is not int or cache["id"] <= 0 or cache["id"] in ids:
            raise ValueError("Invalid or duplicate cache ID")
        if type(cache.get("size_in_bytes")) is not int or cache["size_in_bytes"] < 0:
            raise ValueError("Invalid cache size")
        ids.add(cache["id"])
    return caches


def exact_restores(job: dict) -> list[str]:
    log = api(f"jobs/{int(job['id'])}/logs", "--allow-escape-sequences")
    matches = re.findall(rb'^\S+Z Restored from cache key "(v0-rust-[\w-]+)" full match: true\.\r?$', log, re.MULTILINE)
    keys = [matches[0].decode()] if len(matches) == 1 else []
    # Only the timestamp validator prints this, after the exact workspace restore succeeds.
    paths = re.findall(rb"^\S+Z Restored Rust path dependencies from (rust-path-v2-[\w-]+)\r?$", log, re.MULTILINE)
    if len(paths) == 1 and b"Not reusing Rust path dependencies" not in log:
        keys.append(paths[0].decode())
    return keys


def timestamp(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def candidates(caches: list[dict], job: dict, *, restored_key: str | None = None) -> list[tuple[dict, dict]]:
    family = JOBS.get(job["name"])
    if not family or job["conclusion"] != "success":
        return []
    patterns = [rf"v0-rust-{family}-[0-9a-f]{{8}}-[0-9a-f]{{8}}"]
    if path_job := PATH_JOBS.get(job["name"]):
        patterns.append(rf"rust-path-v2-{path_job}-[0-9a-f]{{16}}-[0-9a-f]{{64}}")
    pattern = re.compile("|".join(patterns))
    entries = [c for c in caches if c["ref"] == "refs/heads/main" and pattern.fullmatch(c["key"])]
    workspaces = sum(c["key"].startswith("rust-path-v2-") for c in entries)
    if len(entries) - workspaces < 2 and workspaces < 3:
        return []
    keys = exact_restores(job) if restored_key is None else [restored_key]
    return [pair for key in keys for pair in older_entries(entries, key, timestamp(job["started_at"]))]


def older_entries(entries: list[dict], key: str, started: datetime) -> list[tuple[dict, dict]]:
    matches = [c for c in entries if c["key"] == key]
    if len(matches) != 1:
        return []
    keep = matches[0]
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
    if key.startswith("rust-path-v2-") and siblings:
        # PRs based on slightly older main commits can still need the previous workspace.
        previous = max(timestamp(c["created_at"]) for c in siblings)
        siblings = [c for c in siblings if timestamp(c["created_at"]) < previous]
        started -= timedelta(hours=1)
    return [(c, keep) for c in siblings if timestamp(c["last_accessed_at"]) < started]


def main() -> None:
    if sys.argv[1:] == ["--check-compiler-cache"]:
        try:
            caches = inventory(os.environ["GITHUB_REPOSITORY"])
        except (KeyError, OSError, ValueError, subprocess.SubprocessError):
            raise SystemExit("Repository cache inventory unavailable.")
        if sum(c["size_in_bytes"] for c in caches) >= CACHE_LIMIT:
            raise SystemExit("Repository cache usage has reached 8 GiB.")
        return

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
    if used >= CACHE_LIMIT:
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
