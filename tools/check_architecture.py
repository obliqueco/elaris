# SPDX-License-Identifier: GPL-3.0-only

"""Check the workspace's architectural boundaries (see "Boundaries" in docs/architecture.md).

Four rules, driven by the tables below:

1. Domain crates (settings, session, commands, ...) never depend on Elaris UI or on a windowing or graphics crate.
2. Elaris UI crates never depend on a browser crate. The framework knows nothing about tabs or history.
3. Operating-system framework crates (objc2, wayland, x11rb, ...) are used only in `src/platform/` and the engine's
   graphics code. Shared browser logic reaches the OS through a facade in `src/platform/`. Where a file uses
   `cfg(target_os)` is deliberately not checked: a conditional that selects a facade or a field is fine,
   and counting them rewards hiding them.
4. No new `allow` or `expect` that hides dead code or a deprecated API. Clippy already denies both warnings, so these
   attributes are the only way in. Only `dead_code` under a platform or feature predicate is exempt. After deleting
   allowances, run this with `--update` to lower the per-file counts in `tools/lint_allow_baseline.json`.

Dependencies come from `cargo metadata --no-deps`, so this needs no network and runs in a second.
"""

import argparse
import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Crates that hold browser behaviour without a UI. They build and test on any host.
DOMAIN_CRATES = (
    "elaris-core",
    "elaris-session",
    "elaris-commands",
    "elaris-bookmark-import",
    "elaris-memory-saver",
    "elaris-migrator",
    "elaris-updater",
)
FRAMEWORK_PREFIX = "elaris-ui"
# Browser crates the framework must not reach, including the application itself.
BROWSER_CRATES = (*DOMAIN_CRATES, "elaris")
# Third-party crates that mean "this crate draws or talks to a window".
PRESENTATION_EXTERNALS = re.compile(r"^(winit|wgpu(-.*)?|naga|accesskit(_.*)?|objc2(-.*)?|windows(-.*)?|raw-window-.*)$")
# Crates that bind an operating system's windowing, graphics or UI framework directly.
OS_CRATE_USE = re.compile(
    r"\b(objc2[a-z_0-9]*|block2|x11rb|wayland_[a-z]+|windows_sys|windows_core|core_foundation|dispatch2?)::"
)
# Where those crates belong: the platform layer, and the engine's graphics presentation (Metal, dmabuf, Wayland).
OS_CODE_HOMES = ("src/platform/", "src/engine/gpu.rs", "src/engine/wayland.rs", "src/engine/wayland/")
SCANNED_ROOTS = ("src", *(f"crates/{name}/src" for name in DOMAIN_CRATES))

ALLOW_BASELINE = ROOT / "tools" / "lint_allow_baseline.json"
RUST_ROOTS = ("build.rs", "src", "crates", "tests", "examples", "benches", "benchmarks", "tools")
# `unused` and `warnings` are groups that contain the two lints.
HIDING_LINTS = ("dead_code", "deprecated", "unused", "warnings")
# Comments, strings and character literals, where text that looks like an attribute or a bracket means nothing.
RUST_NON_CODE = re.compile(
    r'//[^\n]*|/\*|\b[bc]?r(?P<hashes>#*)".*?"(?P=hashes)|"(?:\\.|[^"\\])*"|\'(?:\\[^\n]+?|[^\\\'\n])\'',
    re.DOTALL,
)
BLOCK_DELIMITER = re.compile(r"/\*|\*/")
ATTRIBUTE = re.compile(r"#\s*!?\s*\[")
# The build scripts also define elaris_ui, x11 and wayland_only for platform selection.
PLATFORM_OR_FEATURE = re.compile(
    r"\b(?:unix|windows|x11|wayland_only)\b|"
    r"\b(?:feature|elaris_ui|target_(?:arch|os|family|vendor|env|abi|endian|pointer_width|feature|has_atomic))\s*="
)


def workspace_packages() -> dict:
    output = subprocess.run(
        ("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"),
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout
    return {package["name"]: package for package in json.loads(output)["packages"]}


def workspace_closure(packages: dict, name: str) -> set:
    """Every workspace crate `name` depends on, directly or not, counting dev and build dependencies."""
    seen, pending = set(), [name]
    while pending:
        for dependency in packages[pending.pop()]["dependencies"]:
            if dependency["name"] in packages and dependency["name"] not in seen:
                seen.add(dependency["name"])
                pending.append(dependency["name"])
    return seen


def dependency_violations(packages: dict) -> list:
    problems = []
    for name in DOMAIN_CRATES:
        if name not in packages:
            problems.append(f"{name} is listed as a domain crate but is not in the workspace")
            continue
        reached = sorted(c for c in workspace_closure(packages, name) if c.startswith(FRAMEWORK_PREFIX))
        if reached:
            problems.append(f"{name} must not depend on the UI framework, but reaches {', '.join(reached)}")
        direct = sorted(d["name"] for d in packages[name]["dependencies"] if PRESENTATION_EXTERNALS.match(d["name"]))
        if direct:
            problems.append(f"{name} must not depend on windowing or graphics crates: {', '.join(direct)}")
    for name in sorted(n for n in packages if n.startswith(FRAMEWORK_PREFIX)):
        reached = sorted(set(workspace_closure(packages, name)) & set(BROWSER_CRATES))
        if reached:
            problems.append(f"{name} is framework code and must not depend on browser crates: {', '.join(reached)}")
    return problems


def os_framework_users(root: Path = ROOT) -> list:
    """Source files, relative to `root`, that use an operating-system framework crate."""
    users = []
    for directory in SCANNED_ROOTS:
        for path in sorted((root / directory).rglob("*.rs")):
            text = path.read_text(encoding="utf-8", errors="replace")
            if OS_CRATE_USE.search(text):
                users.append(path.relative_to(root).as_posix())
    return users


def os_framework_violations(users: list) -> list:
    return [
        f"{user} uses an operating-system framework crate; put that code behind a facade in src/platform/"
        for user in users
        if not user.startswith(OS_CODE_HOMES)
    ]


def rust_code(source: str) -> str:
    """Strip literals and comments. Inside a block comment only nested delimiters matter."""
    parts = []
    pos = 0
    while match := RUST_NON_CODE.search(source, pos):
        parts.extend((source[pos:match.start()], " "))
        pos = match.end()
        if match[0] == "/*":
            depth = 1
            for delimiter in BLOCK_DELIMITER.finditer(source, pos):
                depth += 1 if delimiter[0] == "/*" else -1
                if not depth:
                    pos = delimiter.end()
                    break
            else:
                return "".join(parts)
    parts.append(source[pos:])
    return "".join(parts)


def attribute_args(body: str) -> list[str]:
    """Split a cfg_attr predicate and its attributes at top-level commas."""
    args = []
    start = depth = 0
    for i, char in enumerate(body):
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == "," and not depth:
            args.append(body[start:i].strip())
            start = i + 1
    args.append(body[start:].strip())
    return args


def count_attribute(body: str, counts: Counter, conditional: bool = False) -> None:
    match = re.fullmatch(r"(cfg_attr|allow|expect)\s*\((.*)\)", body.strip(), re.DOTALL)
    if not match:
        return
    if match[1] == "cfg_attr":
        predicate, *attributes = attribute_args(match[2])
        conditional = conditional or bool(PLATFORM_OR_FEATURE.search(predicate))
        for attribute in attributes:
            count_attribute(attribute, counts, conditional)
        return
    for name in match[2].split(","):
        lint = name.strip()
        if lint in HIDING_LINTS and not (conditional and lint == "dead_code"):
            counts[lint] += 1


def hidden_lints(source: str) -> Counter:
    """How often `source` allows or expects each of HIDING_LINTS."""
    # Normalize raw identifiers only after stripping literals, including raw strings.
    code = re.sub(r"\br#(?=\w)", "", rust_code(source))
    counts = Counter()
    for start in ATTRIBUTE.finditer(code):
        depth, end = 1, start.end()
        while depth and end < len(code):
            depth += {"[": 1, "]": -1}.get(code[end], 0)
            end += 1
        count_attribute(code[start.end():end - 1], counts)
    return counts


def lint_allowances(root: Path = ROOT) -> dict:
    """Hidden lints per Rust file, relative to `root`, leaving out files with none."""
    found = {}
    for name in RUST_ROOTS:
        start = root / name
        for path in sorted(start.rglob("*.rs")) if start.is_dir() else [start] * start.is_file():
            relative = path.relative_to(root)
            if "target" not in relative.parts:
                counts = hidden_lints(path.read_text(encoding="utf-8", errors="replace"))
                if counts:
                    found[relative.as_posix()] = dict(counts)
    return found


def allowance_violations(baseline: dict, current: dict) -> list:
    return [
        f"{path} has {have} `{lint}` allowance(s), up from {baseline.get(path, {}).get(lint, 0)}; "
        "delete the unused code or use the current API (if the code only moved, move its entry in the baseline)"
        for path, lints in sorted(current.items())
        for lint, have in sorted(lints.items())
        if have > baseline.get(path, {}).get(lint, 0)
    ]


def lowered_baseline(baseline: dict, current: dict) -> dict:
    """`baseline` with every count that has since fallen. Counts never rise."""
    lowered = {}
    for path, lints in baseline.items():
        left = {lint: min(count, current.get(path, {}).get(lint, 0)) for lint, count in lints.items()}
        left = {lint: count for lint, count in left.items() if count}
        if left:
            lowered[path] = left
    return lowered


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--update", action="store_true", help="lower the lint allowance baseline to the current counts")
    args = parser.parse_args()
    try:
        baseline, allowances = json.loads(ALLOW_BASELINE.read_text(encoding="utf-8")), lint_allowances()
        problems = dependency_violations(workspace_packages()) + os_framework_violations(os_framework_users())
        problems += allowance_violations(baseline, allowances)
        if args.update and not problems:
            lowered = lowered_baseline(baseline, allowances)
            ALLOW_BASELINE.write_text(json.dumps(lowered, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"architecture check could not run: {error}", file=sys.stderr)
        return 1
    if problems:
        print("Architecture boundaries broken:", file=sys.stderr)
        print("\n".join(f"  {problem}" for problem in problems), file=sys.stderr)
        return 1
    print("Architecture boundaries hold.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
