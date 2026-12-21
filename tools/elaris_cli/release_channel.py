# SPDX-License-Identifier: GPL-3.0-only
"""Classify the Elaris version used by packaging and publication."""

import argparse
import re

_NUMBER = r"(0|[1-9][0-9]*)"
_VERSION = re.compile(rf"{_NUMBER}\.{_NUMBER}\.{_NUMBER}(?:-(alpha|beta)\.([1-9][0-9]*))?")


def release_channel(version: str) -> str:
    match = _VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Unsupported Elaris release version: {version}")
    major, _, _, prerelease, _ = match.groups()
    return prerelease or ("beta" if major == "0" else "stable")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="Release version without its leading v")
    parser.add_argument("--public", action="store_true", help="Reject private alpha versions")
    args = parser.parse_args()
    try:
        channel = release_channel(args.version)
    except ValueError as error:
        parser.error(str(error))
    if args.public and channel == "alpha":
        parser.error("Alpha releases cannot use a public feed")
    print(channel)


if __name__ == "__main__":
    main()
