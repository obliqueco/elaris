"""Restore input times only for a byte-identical checkout of cached Rust path dependencies in CI."""

import hashlib
import json
import os
import re
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path

DEPENDENCIES = ("crates/elaris-ui*", "crates/procwatch", "vendor", ":!vendor/ladybird")
SWIFTUI = Path("crates/elaris-ui/src/platform/macos/swiftui")
PATCH_CONSUMERS = (
    "parley", "wgpu", "wgpu-core", "wgpu-core-deps-apple", "wgpu-core-deps-wasm",
    "wgpu-core-deps-windows-linux-android", "wgpu-naga-bridge",
)
CONFIG = (
    ".cargo", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/*/Cargo.toml", "clippy.toml", ".clippy.toml",
    ".github/workflows/ci.yml", ".github/actions/rust-path-cache", "tools/ci_rust_cache.py", "tools/check_ui_lints.py",
)
ENVIRONMENT = (
    "GITHUB_JOB", "RUNNER_OS", "RUNNER_ARCH", "ImageOS", "ImageVersion", "CARGO_INCREMENTAL",
    "CARGO_PROFILE_DEV_DEBUG", "CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS", "RUSTC_WRAPPER", "CC", "CXX",
    "CFLAGS", "CXXFLAGS", "LDFLAGS", "MACOSX_DEPLOYMENT_TARGET", "SDKROOT",
)
STAMP = Path("target/ci-path-dependencies.json")


def tracked(paths: tuple[str, ...]) -> list[Path]:
    names = subprocess.check_output(["git", "ls-files", "-z", "--", *paths], text=True)
    return [Path(name) for name in names.split("\0") if name]


def dependency_paths() -> tuple[str, ...]:
    if sys.platform == "darwin":
        return (*DEPENDENCIES, "src/platform/macos/*.swift")
    return (*DEPENDENCIES, f":!{SWIFTUI.as_posix()}/*.swift")


def dependency_inputs() -> list[Path]:
    """The macOS build script watches the SwiftUI directory itself for added or removed sources."""
    files = tracked(dependency_paths())
    if sys.platform == "darwin":
        files.append(SWIFTUI)
    return files


def identity(files: list[Path]) -> str:
    inputs = [str(Path.cwd()), [os.environ.get(name) for name in ENVIRONMENT]]
    digest = hashlib.sha256(json.dumps(inputs).encode())
    for tool in ("rustc", "cargo"):
        digest.update(subprocess.check_output([tool, "-vV"]))
    # Group compatible generations for retention. Restore still requires the entire digest.
    job = "-".join(os.environ.get(name, "") for name in ("GITHUB_JOB", "RUNNER_OS", "RUNNER_ARCH"))
    prefix = f"rust-path-v2-{job}-{digest.hexdigest()[:16]}"
    for path in files:
        if path.resolve() != path.absolute():
            raise ValueError(f"unexpected checkout path: {path}")
        digest.update(f"{path}\0{path.stat().st_mode}\0".encode())
        if path == SWIFTUI and path.is_dir():
            if not set(path.iterdir()).issubset(files):
                raise ValueError("untracked SwiftUI inputs")
        elif path.is_file():
            digest.update(hashlib.sha256(path.read_bytes()).digest())
        else:
            raise ValueError(f"not a regular checkout file: {path}")
    return f"{prefix}-{digest.hexdigest()}"


def outputs(files: list[Path]) -> Iterator[str]:
    """Keep consumers of patched crates with their inputs, not just in a potentially older registry cache."""
    yield STAMP.as_posix()
    names = {p.parent.name for p in files if p.name == "Cargo.toml" and len(p.parts) == 3}
    for name in sorted(names.union(PATCH_CONSUMERS)):
        if not re.fullmatch(r"[a-zA-Z0-9_-]+", name):
            raise ValueError(f"unexpected crate directory: {name}")
        package = "rune-tiny-skia-path" if name == "tiny-skia-path" else name
        library = name.replace("-", "_")
        yield f"target/debug/.fingerprint/{package}-*"
        yield f"target/debug/build/{package}-*"
        yield f"target/debug/deps/lib{library}-*.r*"
        yield f"target/debug/deps/{library}-*.d"


def restore(key: str, files: list[Path]) -> None:
    snapshot = json.loads(STAMP.read_text())
    if not isinstance(snapshot, list) or len(snapshot) != 2 or snapshot[0] != key:
        raise ValueError("cached inputs do not match this checkout")
    times = snapshot[1]
    if not isinstance(times, list) or len(times) != len(files):
        raise ValueError("incomplete input timestamps")
    if not all(type(t) is int and 0 < t <= path.stat().st_mtime_ns for path, t in zip(files, times)):
        raise ValueError("invalid input timestamps")
    # Windows cannot set timestamps with follow_symlinks=False. Recheck the paths before any writes.
    follow = os.utime not in os.supports_follow_symlinks
    if follow and any(path.resolve() != path.absolute() for path in files):
        raise ValueError("redirected dependency path")
    for path, timestamp in zip(files, times):
        os.utime(path, ns=(path.stat().st_atime_ns, timestamp), follow_symlinks=follow)


def main() -> None:
    workspace = os.environ.get("GITHUB_WORKSPACE")
    if os.environ.get("GITHUB_ACTIONS") != "true" or not workspace or Path(workspace) != Path.cwd():
        return
    config = CONFIG
    if sys.platform in ("win32", "darwin"):
        platform = "windows" if sys.platform == "win32" else "macos"
        config = (*CONFIG, f".github/workflows/ladybird-bridge-{platform}.yml")
    if subprocess.check_output(["git", "status", "--porcelain", "--", *dependency_paths(), *config]):
        return
    files = dependency_inputs()
    key = identity(files + tracked(config))
    if sys.argv[1:] == ["prepare"]:
        paths = list(outputs(files))
        STAMP.parent.mkdir(exist_ok=True)
        STAMP.write_text(json.dumps([key, [path.stat().st_mtime_ns for path in files]]))
        print(f"key={key}\npaths<<END", *paths, "END", sep="\n")
    elif sys.argv[1:] == ["restore"]:
        restore(key, files)
        print(f"Restored Rust path dependencies from {key}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Not reusing Rust path dependencies: {error}", file=sys.stderr)
