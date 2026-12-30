"""Commands for building and inspecting upstream Ladybird."""

import argparse
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Optional

from . import cpp, dependencies, patches, ui
from .common import (
    CPP_BUILD_DIR,
    ENGINE,
    ROOT,
    VCPKG_INSTALLED,
    environment_defaults,
    prepare_ladybird_paths,
    require,
    run_step,
    toolchain_identity,
    vcpkg_triplet,
)

BUILD_DIR = Path(os.environ.get("LADYBIRD_BUILD_DIR", ENGINE / "Build" / "release"))
# Written after the Ladybird dependencies build, so a later run can skip them while the fingerprint still matches.
DEPENDENCIES_STAMP = BUILD_DIR / "elaris-dependencies.stamp"
RUNTIME_TARGETS = (
    "elaris_ladybird",
    "WebContent",
    "RequestServer",
    "Hub",
    "ImageDecoder",
    "Compositor",
    "SystemProbe",
    "AudioServer",
    "CameraServer",
    "MediaServer",
    "VideoDecoderServer",
    "WebRTCClient",
)
TEST_TARGETS = (
    "elaris_ladybird_smoke",
    "elaris_ladybird_download_smoke",
    "elaris_ladybird_engine_features",
)
if sys.platform == "darwin":
    # The app bundle's executable is Ladybird's own app target; the bundle step fails without it on a clean build.
    RUNTIME_TARGETS += ("ladybird", "ProcessReaper", "elaris_ladybird_picture_in_picture")
elif sys.platform == "win32":
    # The Windows UI stages Ladybird's DLLs and helper executables together in bin.
    RUNTIME_TARGETS += ("ladybird",)


def toolchain_fingerprint() -> str:
    return hashlib.sha256(toolchain_identity().encode()).hexdigest()


def dependencies_fingerprint(*, legacy: bool = False) -> str:
    """Hash vcpkg inputs, not source patches applied later by CMake."""
    pinned = subprocess.run(
        ["git", "ls-tree", "HEAD", "vendor/ladybird"], cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    digest = hashlib.sha256(pinned.encode())
    manifests = [ENGINE / "vcpkg.json", ENGINE / "vcpkg-configuration.json"]
    manifests += sorted(path for path in (ENGINE / "Meta" / "CMake" / "vcpkg").rglob("*") if path.is_file())
    for path in [*manifests, *sorted(patches.PATCH_DIR.glob("*.patch")), *patches.PORT_PATCHES]:
        if path.is_file():
            if not legacy and path.parent == patches.PATCH_DIR and path.name != "native-dependencies.patch":
                continue
            digest.update(str(path.relative_to(ROOT)).encode())
            digest.update(path.read_bytes())
    return digest.hexdigest()


def write_dependencies_stamp() -> None:
    DEPENDENCIES_STAMP.parent.mkdir(parents=True, exist_ok=True)
    DEPENDENCIES_STAMP.write_text(f"{dependencies_fingerprint()}\n{toolchain_fingerprint()}\n")


def dependencies_are_current(*, upgrade: bool = True) -> bool:
    """True when the dependencies were built from the current sources and toolchain and their vcpkg packages are installed.

    The first stamp line covers the sources; the second the C++ toolchain. A stamp from before the toolchain was
    recorded keeps its dependencies (rebuilding them takes a long time) and is upgraded in place.
    """
    triplet = vcpkg_triplet()
    if not (triplet and (VCPKG_INSTALLED / triplet).is_dir() and DEPENDENCIES_STAMP.is_file()):
        return False
    recorded = DEPENDENCIES_STAMP.read_text().split()
    if not recorded:
        return False
    legacy = recorded[0] != dependencies_fingerprint()
    if legacy and recorded[0] != dependencies_fingerprint(legacy=True):
        return False
    if len(recorded) == 1 and not upgrade:
        return False
    if len(recorded) > 1 and recorded[1:] != [toolchain_fingerprint()]:
        return False
    if upgrade and (legacy or len(recorded) == 1):
        write_dependencies_stamp()
    return True


def _runtime_files_present(triplet: str) -> bool:
    from . import release_engine as native

    if triplet == "x64-windows":
        binaries = CPP_BUILD_DIR / "bin"
        files = [CPP_BUILD_DIR / "lib/elaris_ladybird.lib", binaries / "elaris_ladybird.dll"]
        files.extend(binaries / f"{name}.exe" for name in native.HELPERS | {"ladybird", "ladybird-screen"})
        return all(path.is_file() and path.stat().st_size for path in files) and (
            CPP_BUILD_DIR / "share/Lagom/themes/Default.ini"
        ).is_file()

    suffix = "dylib" if sys.platform == "darwin" else "so"
    layout = {name: path for path, name in native._layout().items()}
    if not native._elf_or_macho(layout["native"] / f"libelaris_ladybird.{suffix}", local=True):
        return False
    helpers = native.HELPERS | ({"ladybird", "ladybird-reaper"} if sys.platform == "darwin" else set())
    for helper in helpers:
        path = layout["helpers"] / helper
        if not native._elf_or_macho(path, local=True) or not os.access(path, os.X_OK):
            return False
    # Linux resources live only in subdirectories such as fonts/ and themes/.
    return any(path.is_file() for path in layout["resources"].rglob("*"))


def local_runtime_is_current() -> bool:
    """Recognize both existing and new CLI builds without modifying or rebuilding them."""
    if not (CPP_BUILD_DIR / "build.ninja").is_file() or not (ENGINE / ".git").exists():
        return False
    names = ("LADYBIRD_MAIN_SOURCE_DIR", "LADYBIRD_CACHE_DIR", "VCPKG_ROOT")
    original = {name: os.environ.get(name) for name in names}
    try:
        pin = subprocess.check_output(["git", "rev-parse", "HEAD:vendor/ladybird"], cwd=ROOT, stderr=subprocess.DEVNULL)
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ENGINE, stderr=subprocess.DEVNULL)
        if pin != revision:
            return False
        prepare_ladybird_paths(normalize_git_pointer=False)
        triplet = vcpkg_triplet()
        if not triplet or not (VCPKG_INSTALLED / triplet / "lib").is_dir():
            return False
        if not dependencies_are_current(upgrade=False):
            return False
        if not cpp.configure_is_current(cpp.configure_command()):
            return False
        if not _runtime_files_present(triplet):
            return False
        probe = subprocess.run(
            ["ninja", "-C", str(CPP_BUILD_DIR), "-n", *RUNTIME_TARGETS],
            env={**os.environ, "LC_ALL": "C"}, capture_output=True, text=True, check=True, timeout=20,
        )
        return probe.stdout.splitlines()[-1:] == ["ninja: no work to do."]
    except (ValueError, OSError, RuntimeError, SystemExit, subprocess.SubprocessError):
        return False
    finally:
        for name, value in original.items():
            if value is None:
                os.environ.pop(name, None)
            else:
                os.environ[name] = value


def build_for_elaris(jobs: Optional[str] = None, *, include_tests: bool = False) -> None:
    """Build Ladybird's dependencies, Elaris bridge, and runtime helpers; tests are opt-in."""
    if not (ENGINE / ".git").exists():
        raise SystemExit("elaris: Ladybird submodule is missing; run ./elaris setup --run --build-ladybird")
    patches.ensure_patches_apply()
    prepare_ladybird_paths()
    require("cmake", "ninja", "rustup")
    jobs = _jobs(jobs)

    windows = vcpkg_triplet() == "x64-windows"
    current = dependencies_are_current()
    if current:
        ui.muted("Ladybird dependencies match the pinned revision; skipping them.")
    else:
        build_dependencies(jobs)
    cpp.cpp_configure(argparse.Namespace(force=windows and not current))
    if windows and not current:
        write_dependencies_stamp()
    targets = (*RUNTIME_TARGETS, *TEST_TARGETS) if include_tests else RUNTIME_TARGETS
    defaults = {"CCACHE_BASEDIR": str(ROOT)}
    if os.environ.get("DISTCC_HOSTS") and "CCACHE_PREFIX" not in os.environ:
        require("ccache", "distcc")
        defaults["CCACHE_PREFIX"] = "distcc"
    with environment_defaults(**defaults):
        run_step(
            "Elaris bridge and helpers", "cmake", "--build", str(CPP_BUILD_DIR),
            "--parallel", jobs, "--target", *targets,
        )


def build_dependencies(jobs: str) -> None:
    # Removed first, so a build interrupted part way cannot leave a stamp that claims the dependencies are complete.
    DEPENDENCIES_STAMP.unlink(missing_ok=True)
    dependencies.install_rust_toolchain()
    dependencies.install_ladybird_toolchain()
    ladybird_script = str(ENGINE / "Meta" / "ladybird.py")
    run_step(
        "Ladybird vcpkg packages", sys.executable, ladybird_script, "vcpkg", "--preset", "Release", "--jobs", jobs,
        cwd=ENGINE,
    )
    if vcpkg_triplet() == "x64-windows":
        # Ladybird only supports the standalone deps command on Unix.
        return
    BUILD_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=BUILD_DIR) as staging:
        script = patches.stage_dependencies(Path(staging), Path(os.environ["VCPKG_ROOT"]))
        run_step(
            "Ladybird dependencies", sys.executable, str(script), "deps", "--preset", "Release", "--jobs", jobs,
            cwd=ENGINE,
        )
    write_dependencies_stamp()


def _linux_limits(cpus: int, memory: int, root: Path, membership: Path) -> tuple[int, int]:
    """A service or container inherits its parents' limits even when its own says 'max'."""
    if not (root / "cgroup.controllers").is_file():
        limit = root / "memory/memory.limit_in_bytes"
        if limit.is_file():
            memory = min(memory, int(limit.read_text()))
        return min(cpus, 4), memory
    rows = membership.read_text().splitlines()
    relative = Path(next((row[3:].lstrip("/") for row in rows if row.startswith("0::")), ""))
    group = root if ".." in relative.parts else root / relative
    while True:
        limit = group / "memory.max"
        if limit.is_file() and (value := limit.read_text().strip()).isdecimal():
            memory = min(memory, int(value))
        quota = group / "cpu.max"
        if quota.is_file():
            budget, period = quota.read_text().split()
            if budget.isdecimal() and int(period) > 0:
                cpus = min(cpus, int(budget) // int(period))
        if group == root:
            return cpus, memory
        group = group.parent


def _linux_available_memory(total: int, meminfo: Path = Path("/proc/meminfo")) -> int:
    for line in meminfo.read_text().splitlines():
        if line.startswith("MemAvailable:"):
            return min(total, int(line.split()[1]) * 1024)
    return total


def _default_jobs() -> int:
    """Leave room for the engine's nested Cargo builds on memory-constrained hosts."""
    cpus = os.cpu_count() or 4
    try:
        if hasattr(os, "sched_getaffinity"):
            cpus = min(cpus, len(os.sched_getaffinity(0)))
        memory = os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE")
        if sys.platform.startswith("linux"):
            cpus, memory = _linux_limits(cpus, _linux_available_memory(memory), Path("/sys/fs/cgroup"), Path("/proc/self/cgroup"))
    except (AttributeError, ValueError, OSError):
        return max(1, min(cpus, 4))
    return max(1, min(cpus, memory // (3 * 1024**3), 12))


def _jobs(requested: Optional[str]) -> str:
    value = requested or os.environ.get("ELARIS_JOBS")
    if value is None:
        return str(_default_jobs())
    try:
        count = int(value)
    except ValueError as error:
        raise SystemExit("elaris: build job count must be a positive integer") from error
    if count < 1:
        raise SystemExit("elaris: build job count must be a positive integer")
    return str(count)


def engine_build(_args: argparse.Namespace) -> None:
    build_for_elaris(_args.jobs, include_tests=_args.tests)


def engine_status(_args: argparse.Namespace) -> None:
    if not (ENGINE / ".git").exists():
        raise SystemExit("elaris: Ladybird submodule is missing; run ./elaris setup")
    pinned = subprocess.run(
        ["git", "ls-tree", "HEAD", "vendor/ladybird"], cwd=ROOT,
        check=True, capture_output=True, text=True,
    ).stdout.split()
    checked = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=ENGINE,
        check=True, capture_output=True, text=True,
    ).stdout.strip()
    revision = pinned[2] if len(pinned) > 2 else "unknown"
    dirty = subprocess.run(
        ["git", "status", "--porcelain"], cwd=ENGINE,
        check=True, capture_output=True, text=True,
    ).stdout.strip()
    matches = revision == checked
    ui.heading("Ladybird engine")
    ui.table([
        ("Pinned revision", revision, None),
        ("Checked out", checked, None),
        ("Revision status", "matches pin" if matches else "differs from pin", "success" if matches else "warning"),
        ("Build artifacts", f"{'present' if BUILD_DIR.is_dir() else 'absent'} ({BUILD_DIR})", None),
        ("Checkout status", "modified" if dirty else "clean", "warning" if dirty else "success"),
    ])


def register_commands(commands) -> None:
    engine = commands.add_parser("engine", help="Build or inspect the Ladybird engine")
    subcommands = engine.add_subparsers(dest="engine_command", required=True)
    for name, handler, help_text in (
        ("build", engine_build, "Build Ladybird and its Elaris bridge"),
        ("status", engine_status, "Show the pinned revision and build status"),
    ):
        subcommand = subcommands.add_parser(name, help=help_text)
        subcommand.set_defaults(handler=handler)
        if handler is engine_build:
            subcommand.add_argument("--jobs", help="Parallel build jobs (default: ELARIS_JOBS or available CPU and memory)")
            subcommand.add_argument("--tests", action="store_true", help="Also build Elaris bridge test executables")
