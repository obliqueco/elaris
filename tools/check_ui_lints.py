# SPDX-License-Identifier: GPL-3.0-only

"""Ratchet the `unwrap`, `expect` and `todo` uses in Elaris UI's non-test code.

The framework crates allow clippy::unwrap_used, expect_used and todo because the imported Rune source still has
many. This runs those lints as warnings, counts them per crate, and fails when a count rises above
`tools/ui_lint_baseline.json` (macOS and other hosts) or `tools/ui_lint_baseline_linux.json` (Linux), so none grows.
Fix some and run `python3 tools/check_ui_lints.py --update` on that host to lower its baseline.
See "Quality policy" in docs/ElarisUI.md.
"""

import argparse
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINTS = ("unwrap_used", "expect_used", "todo")


def baseline_path(platform: str) -> Path:
    # Linux compiles X11 and D-Bus modules that macOS does not. Keep each ratchet independent.
    name = "ui_lint_baseline_linux.json" if platform.startswith("linux") else "ui_lint_baseline.json"
    return Path(__file__).resolve().parent / name


def framework_packages() -> list:
    metadata = subprocess.run(
        ("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"),
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout
    return sorted(p["name"] for p in json.loads(metadata)["packages"] if p["name"].startswith("elaris-ui"))


def count(messages: str, packages: list) -> dict:
    """Lint hits per crate, from cargo's JSON diagnostics."""
    counts = {name: Counter() for name in packages}
    seen = set()
    for line in messages.splitlines():
        try:
            record = json.loads(line)
        except ValueError:
            continue
        if record.get("reason") != "compiler-message":
            continue
        message = record["message"]
        code = (message.get("code") or {}).get("code", "")
        lint = code.removeprefix("clippy::")
        package = record["package_id"].split("/")[-1].split("#")[0].split("@")[0]
        span = next((s for s in message["spans"] if s["is_primary"]), None)
        if lint not in LINTS or span is None or package not in counts:
            continue
        key = (package, lint, span["file_name"], span["line_start"], span["column_start"])
        if key not in seen:  # a lib built twice, or shared by two targets, reports each hit once
            seen.add(key)
            counts[package][lint] += 1
    return {name: {lint: counts[name][lint] for lint in LINTS if counts[name][lint]} for name in packages}


def measure() -> dict:
    """Keep this pass's build scripts separate from workspace Clippy, which uses different CLIPPY_ARGS."""
    packages = framework_packages()
    command = ["cargo", "clippy", "--locked", "--message-format=json"]
    for name in packages:
        command += ["-p", name]
        if (ROOT / "crates" / name / "build.rs").is_file():
            command += ["--config", f"profile.dev.package.{name}.debug=0"]
    command += ["--"] + [f"-Wclippy::{lint}" for lint in LINTS]
    run = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if run.returncode:
        print(run.stderr, file=sys.stderr)
        raise SystemExit("clippy failed")
    return count(run.stdout, packages)


def regressions(baseline: dict, current: dict) -> list:
    return [
        f"{package}: {lint} {have} > {baseline.get(package, {}).get(lint, 0)}"
        for package, lints in current.items()
        for lint, have in lints.items()
        if have > baseline.get(package, {}).get(lint, 0)
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--update", action="store_true", help="write the current counts as the new baseline")
    current = measure()
    path = baseline_path(sys.platform)
    if parser.parse_args().update:
        path.write_text(json.dumps(current, indent=2, sort_keys=True) + "\n")
        print(f"Wrote {path.relative_to(ROOT)}")
        return 0
    baseline = json.loads(path.read_text())
    worse = regressions(baseline, current)
    if worse:
        print("New unwrap/expect/todo in Elaris UI (return errors, or justify with a local #[allow]):", file=sys.stderr)
        print("\n".join(f"  {entry}" for entry in worse), file=sys.stderr)
        return 1
    print("No new unwrap/expect/todo in Elaris UI.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
