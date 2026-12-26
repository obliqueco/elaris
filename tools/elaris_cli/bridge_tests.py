"""Builds the current C++ bridge and tests against a tested runtime, without reconfiguring Ladybird.

CI always rebuilds the tests in `release_engine.TEST_ONLY`. On a partial match it also recompiles bridge.cpp,
once for the shipping library and once with the private session probes, before building the tests.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import cpp
from .common import CPP_BUILD_DIR, ROOT, VCPKG_INSTALLED, vcpkg_triplet

TESTS = ROOT / "bridge" / "tests"
BRIDGE = ROOT / "bridge" / "src" / "bridge.cpp"
SOURCES = {
    "elaris_ladybird_smoke": TESTS / "smoke.cpp",
    "elaris_ladybird_download_smoke": TESTS / "download_smoke.cpp",
}


def rebuild_bridge(database: list[dict]) -> None:
    """Replay only the two compile and link edges from the matching CMake build."""
    suffix = "dylib" if sys.platform == "darwin" else "so"
    libraries = {
        "elaris_ladybird": f"lib/libelaris_ladybird.{suffix}",
        "elaris_session_probes": f"probes/libelaris_session_probes.{suffix}",
    }
    for library in libraries.values():
        (CPP_BUILD_DIR / library).unlink(missing_ok=True)
    commands = [shlex.split(entry["command"]) for entry in database if Path(entry["file"]) == BRIDGE]

    def rebuild(target: str) -> None:
        library = libraries[target]
        compile_command, = [cmd for cmd in commands if f"-D{target}_EXPORTS" in cmd]
        obj = compile_command[compile_command.index("-o") + 1]
        probes = "-DELARIS_BUILD_SMOKE_TESTS" in compile_command
        if (not obj.startswith(f"CMakeFiles/{target}.dir/") or not obj.endswith("/bridge.cpp.o")
                or probes != (target == "elaris_session_probes") or compile_command[-2:] != ["-c", str(BRIDGE)]):
            raise SystemExit(f"elaris: unexpected compile command for {target}")
        (CPP_BUILD_DIR / obj).unlink(missing_ok=True)
        link = shlex.split(subprocess.check_output(
            ["ninja", "-t", "commands", "-s", library], cwd=CPP_BUILD_DIR, text=True,
        ))
        if (link[:2] != [":", "&&"] or link[-2:] != ["&&", ":"] or obj not in link
                or link[link.index("-o") + 1] != library):
            raise SystemExit(f"elaris: unexpected link command for {target}")
        subprocess.run(compile_command, cwd=CPP_BUILD_DIR, check=True)
        subprocess.run(link[2:-2], cwd=CPP_BUILD_DIR, check=True)

    with ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(rebuild, libraries))


def build_command(target: str, database: list[dict]) -> list[str]:
    """The full build's own compiler and flags for this test, linking in the same step."""
    source = SOURCES[target]
    entry = next(entry for entry in database if Path(entry["file"]) == source)
    command = shlex.split(entry["command"])
    command.remove("-c")
    command[command.index("-o") + 1] = str(CPP_BUILD_DIR / "bin" / target)
    suffix = "dylib" if sys.platform == "darwin" else "so"
    libraries = [CPP_BUILD_DIR / "lib", VCPKG_INSTALLED / str(vcpkg_triplet()) / "lib"]
    command.append(str(CPP_BUILD_DIR / "probes" / f"libelaris_session_probes.{suffix}"))
    command += [f"-Wl,-rpath,{path}" for path in (CPP_BUILD_DIR / "probes", *libraries)]
    if sys.platform != "darwin":
        command += [f"-Wl,-rpath-link,{path}" for path in libraries]
    return command


def extension_files() -> list[str]:
    """The files CMake packs for the engine feature test, so stray files in the folder never reach the fixture."""
    cmake = (ROOT / "bridge" / "CMakeLists.txt").read_text()
    return re.search(r"set\(extension_files ([^)]+)\)", cmake)[1].split()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--tidy", action="store_true", help="run clang-tidy on the rebuilt tests instead")
    relink = os.environ.get("ELARIS_RELINK_BRIDGE") == "true"
    if parser.parse_args().tidy:
        cpp.tidy_sources(([BRIDGE] if relink else []) + list(SOURCES.values()))
        return
    # Whatever fails below, ctest must not find an executable or fixture from an earlier build.
    fixture = CPP_BUILD_DIR / "elaris-fixture.xpi"
    for output in (fixture, *(CPP_BUILD_DIR / "bin" / target for target in SOURCES)):
        output.unlink(missing_ok=True)
    database = json.loads((CPP_BUILD_DIR / "compile_commands.json").read_text())
    if relink:
        rebuild_bridge(database)
    (CPP_BUILD_DIR / "bin").mkdir(exist_ok=True)
    commands = [build_command(target, database) for target in SOURCES]
    if sys.platform == "darwin":
        # Only the macOS workflow runs the engine feature test, which installs this extension.
        commands.append(["cmake", "-E", "chdir", str(TESTS / "extension"),
                         "cmake", "-E", "tar", "cf", str(fixture), "--format=zip", *extension_files()])
    with ThreadPoolExecutor() as pool:
        results = list(pool.map(lambda command: subprocess.run(command, cwd=CPP_BUILD_DIR, check=False), commands))
    if any(result.returncode for result in results):
        raise SystemExit("elaris: the bridge tests did not build against the tested runtime")


if __name__ == "__main__":
    main()
