# SPDX-License-Identifier: GPL-3.0-only

"""Check that the UI framework builds from this repository and not from an external checkout.

Elaris UI lives in `crates/`. Nothing in `Cargo.lock` may resolve from a Git source of the standalone Rune fork,
and every Elaris UI crate carries the same `clippy.toml` (clippy reads the one beside each crate's manifest).
"""

import re
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # Python 3.9 and 3.10
    try:
        import tomli as tomllib
    except ModuleNotFoundError:
        try:
            from pip._vendor import tomli as tomllib
        except ImportError:
            sys.exit("Install tomli or set ELARIS_PYTHON to Python 3.11 or newer.")

FORK = re.compile(r"git\+https?://github\.com/(?:obliqueco|elarisbrowser|anomalyco)/rune(?:\.git)?[?#]", re.IGNORECASE)


def external_ui_sources(lock: dict) -> list[str]:
    """Names and sources of locked packages that come from a standalone Rune repository."""
    return [
        f"{package['name']} ({package['source']})"
        for package in lock.get("package", [])
        if FORK.match(package.get("source") or "")
    ]


def stale_clippy_configs(crates: Path) -> list[str]:
    """Elaris UI crates whose clippy.toml is missing or differs from the one in `elaris-ui`."""
    reference = (crates / "elaris-ui" / "clippy.toml").read_text()
    stale = []
    for directory in sorted(crates.glob("elaris-ui*")):
        config = directory / "clippy.toml"
        if (directory / "Cargo.toml").exists() and (not config.is_file() or config.read_text() != reference):
            stale.append(directory.name)
    return stale


def main() -> int:
    try:
        offenders = external_ui_sources(tomllib.loads(Path("Cargo.lock").read_text(encoding="utf-8")))
    except (OSError, tomllib.TOMLDecodeError) as error:
        print(error, file=sys.stderr)
        return 1
    stale = stale_clippy_configs(Path("crates"))
    if stale:
        print("These Elaris UI crates need crates/elaris-ui/clippy.toml copied in:", ", ".join(stale), file=sys.stderr)
        return 1
    if offenders:
        print("The UI framework must come from this repository, but these packages use the Rune fork:", file=sys.stderr)
        print("\n".join(f"  {entry}" for entry in offenders), file=sys.stderr)
        return 1
    print("No package resolves from an external Rune repository.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
