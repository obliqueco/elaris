#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Package an already-built Linux Elaris prefix for Ubuntu 24.04."""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from native_package import stage_prefix, validate_prefix

ARCHES = {"x86_64": "amd64", "aarch64": "arm64"}
PART = r"(?:0|[1-9][0-9]*)"
VERSION = re.compile(rf"({PART}\.{PART}\.{PART})(?:-(alpha|beta)\.([1-9][0-9]*))?")


def debian_version(version: str) -> str:
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError("use a release version such as 0.1.0-beta.1 (without the tag's leading v)")
    core, channel, number = match.groups()
    upstream = f"{core}~{channel}.{number}" if channel else core
    return f"{upstream}-1"


def shared_library_dependencies(work: Path, private: Path) -> str:
    # Let Debian map system SONAMEs and symbol versions to actual runtime packages. Scan the
    # helpers and libraries too (including dlopen-loaded bundled FFmpeg), not just the browser.
    (work / "debian/control").write_text("Source: elaris\n\nPackage: elaris\nArchitecture: any\n", encoding="utf-8")
    elfs = []
    for path in sorted(private.rglob("*")):
        if path.is_file():
            with path.open("rb") as file:
                if file.read(4) == b"\x7fELF":
                    elfs.append(str(path.relative_to(work)))
    env = os.environ.copy()
    env.pop("LD_LIBRARY_PATH", None)
    output = subprocess.check_output(
        ["dpkg-shlibdeps", "-O", "-xelaris", f"-l{private / 'lib'}", *elfs],
        cwd=work, env=env, text=True,
    )
    # A static fixture may have no shared dependencies. Real bundles must never ignore an
    # unresolved library; dpkg-shlibdeps errors fail packaging rather than emitting a bad .deb.
    if not output.strip():
        return ""
    dependencies = output.strip().removeprefix("shlibs:Depends=")
    if "\n" in dependencies or dependencies == output.strip():
        raise ValueError(f"unexpected output from dpkg-shlibdeps: {output.strip()}")
    return dependencies


def build(prefix: Path, output: Path, version: str, arch: str) -> Path:
    package_version = debian_version(version)
    deb_arch = ARCHES[arch]
    host_arch = subprocess.check_output(["dpkg-architecture", "-qDEB_HOST_ARCH"], text=True).strip()
    if host_arch != deb_arch:
        raise ValueError(f"run packaging on {deb_arch}, not {host_arch}; dependency metadata is architecture-specific")

    validate_prefix(prefix, arch)
    filename = f"Elaris-{version}-linux-{arch}.deb"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".elaris-deb-", dir=output) as temporary:
        work = Path(temporary)
        package = work / "debian/elaris"
        private = stage_prefix(prefix, package)
        metadata = package / "DEBIAN"
        metadata.mkdir()
        metadata.chmod(0o755)
        linked = shared_library_dependencies(work, private)
        # The Vulkan loader can be dlopen'd, and roots for HTTPS are data, not ELF dependencies.
        deps = [dependency.strip() for dependency in linked.split(",") if dependency.strip()]
        for dependency in ("ca-certificates", "libvulkan1", "libwayland-client0", "libx11-6", "libx11-xcb1",
                           "libxcursor1", "libxi6", "libxrandr2", "libxkbcommon-x11-0"):
            if not any(re.match(rf"{dependency}(?:[\s:]|$)", clause) for clause in deps):
                deps.append(dependency)
        (metadata / "control").write_text(
            f"Package: elaris\nVersion: {package_version}\nArchitecture: {deb_arch}\n"
            "Section: web\nPriority: optional\nMaintainer: Elaris Browser <info@elarisbrowser.com>\n"
            f"Depends: {', '.join(deps)}\nHomepage: https://elarisbrowser.com\n"
            "Description: Elaris web browser\n A desktop web browser powered by Ladybird.\n",
            encoding="utf-8",
        )
        (metadata / "control").chmod(0o644)
        result = work / filename
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "-z3", "--build", package, result], check=True)
        result.replace(output / filename)
    return output / filename


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prefix", type=Path)
    parser.add_argument("version")
    parser.add_argument("arch", choices=ARCHES)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        print(build(args.prefix.resolve(strict=True), args.output.resolve(), args.version, args.arch))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
