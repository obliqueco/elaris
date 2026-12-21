#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Package a tested Linux Elaris prefix as a native Fedora RPM."""

from __future__ import annotations

import argparse
import platform
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from native_package import APPLICATION, ROOT, stage_prefix, validate_prefix

ARCHES = ("x86_64", "aarch64")
PART = r"(?:0|[1-9][0-9]*)"
VERSION = re.compile(rf"({PART}\.{PART}\.{PART})(?:-(alpha|beta)\.([1-9][0-9]*))?")
CAPABILITY = re.compile(r"[A-Za-z0-9_./+()@-]+")


def rpm_version(version: str) -> str:
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError("use a release version such as 0.1.0-beta.1 (without the leading v)")
    core, channel, number = match.groups()
    return f"{core}~{channel}.{number}" if channel else core


def private_requires_filter(private: Path, elfdeps: Path) -> str:
    # Do not drop dependencies just because a SONAME matches. Match only the
    # exact capabilities (including the symbol version) of bundled libraries.
    capabilities = set()
    for library in sorted((private / "lib").iterdir()):
        if not library.is_file():
            continue
        with library.open("rb") as source:
            if source.read(4) != b"\x7fELF":
                continue
        provides = subprocess.check_output([elfdeps, "--provides", library], text=True)
        for capability in provides.splitlines():
            if not CAPABILITY.fullmatch(capability):
                raise ValueError(f"unexpected RPM ELF capability from {library.name}: {capability}")
            capabilities.add(capability)
    if not capabilities:
        return ""
    # RPM macro expansion consumes backslashes, so use POSIX bracket literals.
    alternatives = "|".join(re.sub(r"([.()+])", r"[\1]", item) for item in sorted(capabilities))
    return f"%global __requires_exclude ^({alternatives})$\n"


def spec_text(version: str, arch: str, lib_dir: str, excludes: str) -> str:
    return f"""%global debug_package %{{nil}}
%global _build_id_links none
%global __provides_exclude_from ^/usr/{lib_dir}/elaris/
{excludes}Name: elaris
Version: {version}
Release: 1
Summary: Elaris web browser
License: GPL-3.0-only
URL: https://elarisbrowser.com
BuildArch: {arch}
Requires: ca-certificates
Requires: vulkan-loader%{{?_isa}}
Requires: libwayland-client%{{?_isa}}
Requires: libX11%{{?_isa}}
Requires: libX11-xcb%{{?_isa}}
Requires: libXcursor%{{?_isa}}
Requires: libXi%{{?_isa}}
Requires: libXrandr%{{?_isa}}
Requires: libxkbcommon-x11%{{?_isa}}

%description
A desktop web browser powered by Ladybird.

%install
mkdir -p "%{{buildroot}}"
cp -a "%{{_topdir}}/stage/." "%{{buildroot}}/"

%files
%defattr(-,root,root,-)
/usr/bin/elaris
/usr/{lib_dir}/elaris
/usr/share/applications/{APPLICATION}.desktop
/usr/share/icons/hicolor/*/apps/{APPLICATION}.*
%license /usr/share/licenses/elaris/LICENSE
%doc /usr/share/doc/elaris/THIRD_PARTY_NOTICES.md
"""


def build(prefix: Path, version: str, arch: str, output: Path) -> Path:
    version_field = rpm_version(version)
    if platform.system() != "Linux" or platform.machine() != arch:
        raise ValueError(f"run packaging on native {arch} Fedora")
    rpm_arch = subprocess.check_output(["rpm", "--eval", "%{_arch}"], text=True).strip()
    if rpm_arch != arch:
        raise ValueError(f"RPM reports architecture {rpm_arch}, expected {arch}")
    lib_path = subprocess.check_output(["rpm", "--eval", "%{_libdir}"], text=True).strip()
    if lib_path not in ("/usr/lib", "/usr/lib64"):
        raise ValueError(f"unexpected RPM library directory: {lib_path}")
    lib_dir = Path(lib_path).name
    elfdeps = Path(subprocess.check_output(
        ["rpm", "--eval", "%{_rpmconfigdir}/elfdeps"], text=True,
    ).strip())
    validate_prefix(prefix, arch)
    output.mkdir(parents=True, exist_ok=True)
    filename = f"Elaris-{version}-linux-{arch}.rpm"
    with tempfile.TemporaryDirectory(prefix=".elaris-rpm-", dir=output) as temporary:
        work = Path(temporary)
        stage = work / "stage"
        private = stage_prefix(prefix, stage, lib_dir)
        license_dir = stage / "usr/share/licenses/elaris"
        license_dir.mkdir(parents=True)
        shutil.move(stage / "usr/share/doc/elaris/copyright", license_dir / "LICENSE").chmod(0o644)
        spec = work / "elaris.spec"
        spec.write_text(spec_text(version_field, arch, lib_dir, private_requires_filter(private, elfdeps)),
                        encoding="utf-8")
        subprocess.run(["rpmbuild", "-bb", "--define", f"_topdir {work}", spec], check=True)
        result = work / f"RPMS/{arch}/elaris-{version_field}-1.{arch}.rpm"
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
        print(build(args.prefix.resolve(strict=True), args.version, args.arch, args.output.resolve()))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
