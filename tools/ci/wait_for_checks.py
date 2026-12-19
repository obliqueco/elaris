# SPDX-License-Identifier: GPL-3.0-only

"""Wait until every check a pull request is expected to have has registered and passed, for one exact commit.

A commit is not green because the checks seen so far passed. Workflows with a `paths:` filter, and other late checks
register minutes after the cheap ones, so "all visible checks passed" is true early and means
nothing. This derives the expected set from `.github/workflows` and the files the pull request changes, then
refuses to report success until each expected workflow has a run on the exact head commit and every check on that
commit has finished successfully.

    python3 tools/ci/wait_for_checks.py <pr-number> [--timeout SECONDS] [--interval SECONDS]

Exit status: 0 green, 1 a check failed, 2 timed out, 3 head moved while waiting.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from dataclasses import dataclass

# CodeQL runs outside `.github/workflows` and is slow; it is neither waited for nor allowed to fail the wait.
IGNORED_CHECKS = re.compile(r"^(CodeQL|Analyze \(.*\))$")

GOOD = {"success", "neutral", "skipped"}
# What a finished check that is not green looks like.
BAD = {"failure", "cancelled", "timed_out", "action_required", "startup_failure", "stale"}


@dataclass(frozen=True)
class Workflow:
    name: str
    # `None` means every pull request triggers it.
    paths: tuple[str, ...] | None
    triggered_by_pull_request: bool


def parse_workflow(text: str) -> Workflow:
    """Reads a workflow's name and its `pull_request` trigger without a YAML dependency.

    Only the shapes these workflows use are understood: a top-level `name:`, a top-level `on:` block (or an inline
    `on: pull_request` / `on: [pull_request, ...]`), and a `pull_request:` key with an optional block `paths:` list.
    Anything else is treated as "always runs", which can only make the wait stricter, never let a missing check
    through.
    """
    name = re.search(r"^name:\s*(.+?)\s*$", text, re.MULTILINE)
    title = name.group(1).strip("\"'") if name else ""
    on_block = re.search(r"^on:[ \t]*\n((?:[ \t]+.*\n|\n)+)", text + "\n", re.MULTILINE)
    if not on_block:
        inline = re.search(r"^on:[ \t]*(\S.*)$", text, re.MULTILINE)
        if inline and not re.search(r"\bpull_request\b", inline.group(1)):
            return Workflow(title, None, False)
        return Workflow(title, None, True)
    block = on_block.group(1)
    trigger = re.search(r"^  pull_request:[ \t]*(.*)$", block, re.MULTILINE)
    if not trigger:
        return Workflow(title, None, False)
    body = block[trigger.end() :]
    following = re.search(r"^  \S", body, re.MULTILINE)
    body = body[: following.start()] if following else body
    paths = re.search(r"^    paths:[ \t]*(.*)\n((?:[ \t]*#.*\n|      -.*\n)*)", body + "\n", re.MULTILINE)
    if not paths:
        return Workflow(title, None, True)
    items = [re.sub(r"\s+#.*$", "", line).strip() for line in paths.group(2).splitlines() if line.strip().startswith("-")]
    patterns = tuple(item[1:].strip().strip("\"'") for item in items)
    # An inline or empty list is a shape not understood: run for every pull request.
    return Workflow(title, patterns or None, True)


def glob_matches(pattern: str, path: str) -> bool:
    """GitHub's path filter: `**` crosses directories, `*` does not."""
    regex = ""
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            regex += "(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            regex += ".*"
            i += 2
        elif pattern[i] == "*":
            regex += "[^/]*"
            i += 1
        else:
            regex += re.escape(pattern[i])
            i += 1
    return re.fullmatch(regex, path) is not None


def expected_workflows(workflows: list[Workflow], changed: list[str]) -> list[str]:
    """Names of the workflows a pull request touching `changed` must run."""
    names = []
    for workflow in workflows:
        if not workflow.triggered_by_pull_request:
            continue
        if workflow.paths is None or any(glob_matches(p, f) for p in workflow.paths for f in changed):
            names.append(workflow.name)
    return sorted(names)


@dataclass(frozen=True)
class Verdict:
    state: str  # "green", "failed", "waiting"
    detail: str


def evaluate(expected: list[str], checks: list[dict], runs: dict[str, dict]) -> Verdict:
    """Judges the checks seen on a commit.

    `checks` are check runs (`name`, `status`, `conclusion`); `runs` maps a workflow name to its latest run
    (`status`, `conclusion`), which is how a workflow with a matrix (many check names) is recognised as registered
    and as finished. An expected workflow must have finished with a good conclusion.
    """
    checks = [c for c in checks if not IGNORED_CHECKS.match(c["name"])]
    failed = [c["name"] for c in checks if c.get("status") == "completed" and c.get("conclusion") in BAD]
    if failed:
        return Verdict("failed", "failed: " + ", ".join(sorted(failed)))
    registered = set(runs) | {c["name"] for c in checks}
    missing = [name for name in expected if name not in registered]
    if missing:
        return Verdict("waiting", "not yet registered: " + ", ".join(missing))
    unfinished = [c["name"] for c in checks if c.get("status") != "completed"]
    unfinished += [n for n in expected if n in runs and runs[n].get("status") != "completed"]
    if unfinished:
        return Verdict("waiting", "still running: " + ", ".join(sorted(set(unfinished))))
    unknown = [c["name"] for c in checks if c.get("conclusion") not in GOOD]
    unknown += [n for n in expected if n in runs and runs[n].get("conclusion") not in GOOD]
    if unknown:
        return Verdict("failed", "unexpected conclusion: " + ", ".join(sorted(set(unknown))))
    return Verdict("green", f"{len(checks)} checks passed")


def gh(*args: str, attempts: int = 4) -> str:
    """Runs `gh`, retrying transient API failures; a wait of hours must not die on one dropped request."""
    for attempt in range(attempts):
        try:
            return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
        except subprocess.CalledProcessError:
            if attempt == attempts - 1:
                raise
            time.sleep(2 ** attempt)
    raise AssertionError("unreachable")


def repository() -> str:
    return gh("repo", "view", "--json", "nameWithOwner", "-q", ".nameWithOwner").strip()


def pull_request(number: str) -> tuple[str, list[str]]:
    """The head commit and every path the pull request changes (all pages, renames counted on both sides)."""
    repo = repository()
    head = json.loads(gh("pr", "view", number, "--json", "headRefOid"))["headRefOid"]
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/pulls/{number}/files?per_page=100"))
    paths = []
    for page in pages:
        for entry in page:
            paths += [entry["filename"], *([entry["previous_filename"]] if "previous_filename" in entry else [])]
    return head, paths


def head_workflows(sha: str) -> list[Workflow]:
    """The workflow definitions as they are at `sha`, not in whatever is checked out here."""
    repo = repository()
    listing = json.loads(gh("api", f"repos/{repo}/contents/.github/workflows?ref={sha}"))
    return [
        parse_workflow(gh("api", "-H", "Accept: application/vnd.github.raw", f"repos/{repo}/contents/{entry['path']}?ref={sha}"))
        for entry in sorted(listing, key=lambda e: e["path"])
        if entry["name"].endswith(".yml")
    ]


def observed(sha: str) -> tuple[list[dict], dict[str, dict]]:
    """Workflow runs first, then check runs: a run seen here has had its checks created by the time they are read."""
    repo = repository()
    workflow_runs = json.loads(gh("api", f"repos/{repo}/actions/runs?head_sha={sha}&per_page=100"))["workflow_runs"]
    runs: dict[str, dict] = {}
    for run in sorted(workflow_runs, key=lambda r: r["id"]):
        runs[run["name"]] = run
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/commits/{sha}/check-runs?per_page=100"))
    return [run for page in pages for run in page["check_runs"]], runs


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("pr")
    parser.add_argument("--timeout", type=int, default=3 * 3600)
    parser.add_argument("--interval", type=int, default=60)
    args = parser.parse_args()

    head, changed = pull_request(args.pr)
    workflows = head_workflows(head)
    expected = expected_workflows(workflows, changed)
    print(f"commit {head[:12]}; expecting workflows: {', '.join(expected)} (CodeQL ignored)")

    deadline = time.monotonic() + args.timeout
    last = ""
    while True:
        if pull_request(args.pr)[0] != head:
            print("head commit moved; start again for the new commit", file=sys.stderr)
            return 3
        checks, runs = observed(head)
        verdict = evaluate(expected, checks, runs)
        if verdict.detail != last:
            print(f"[{time.strftime('%H:%M:%S')}] {verdict.state}: {verdict.detail}", flush=True)
            last = verdict.detail
        if verdict.state == "green":
            if pull_request(args.pr)[0] != head:
                print("head commit moved; start again for the new commit", file=sys.stderr)
                return 3
            return 0
        if verdict.state == "failed":
            return 1
        if time.monotonic() > deadline:
            print("timed out waiting for checks", file=sys.stderr)
            return 2
        time.sleep(args.interval)


if __name__ == "__main__":
    sys.exit(main())
