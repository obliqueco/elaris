"""Assemble Elaris's app bundles: a macOS .app and a Linux prefix tree, each with Ladybird's engine and the brand icon."""


from __future__ import annotations
import importlib.util
import plistlib
import re
import shutil
import subprocess
import sys
from pathlib import Path

from . import engine, ui
from .common import ENGINE, ROOT, VCPKG_INSTALLED, run, vcpkg_triplet
from .release_channel import release_channel
from .version import application_version

ASSETS = ROOT / "assets"
PACKAGING = ROOT / "packaging"
LINUX_ASSETS = PACKAGING / "linux"
# Compiled from the brand kit's Icon Composer documents, so the designer's layers and gradient carry over.
APP_ICONS = ASSETS / "brand-kit" / "apple" / "Icon Exports"
# Release builds use Eclipse. Dev and Canary share Honey (light) and Graphite (dark).
# The app reads the channel from Info.plist and adds a DEV or ALPHA tag to its Dock icon.
APP_ICON_SOURCES = {
    "stable": APP_ICONS / "Icon.icon",
    "alpha": APP_ICONS / "Icon.icon",
    "beta": APP_ICONS / "Icon.icon",
    "dev": APP_ICONS / "Icon-Dev.icon",
    "canary": APP_ICONS / "Icon-Dev.icon",
}
APP_ID = "org.elarisbrowser.Elaris"
ENGINE_BUILD = ROOT / "build" / "cpp-ladybird"
LADYBIRD_APP = ENGINE_BUILD / "bin" / "Ladybird.app"
# Ladybird's packager rewrites rpaths, copies linked libraries, and re-signs; Elaris reuses it rather than repeat it.
LADYBIRD_MACOS_TOOL = ENGINE / "Meta" / "package-macos-test-bundle.py"
# Elaris's app icon replaces Ladybird's own, so the engine's copies of these two are left behind.
LADYBIRD_APP_ICON_FILES = ("Assets.car", "app_icon.icns")
# Ladybird's own app binary; Elaris ships only the helper processes.
LADYBIRD_APP_BINARY = "ladybird"
LADYBIRD_WEB_CONTENT_HELPER = "ladybird-render"


def _copy_if_changed(source: Path, destination: Path) -> bool:
    """Copy `source` over `destination` when the source is newer. Returns whether it copied.

    The copy takes a fresh modification time on purpose: Launch Services caches an app's icon by file time,
    so a copy that kept the source's older time can keep showing a stale icon in the Dock. Times are compared,
    not contents, because signing rewrites the bundled executable and it would otherwise never match again.
    """
    if destination.exists() and destination.stat().st_mtime_ns >= source.stat().st_mtime_ns:
        return False
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    shutil.copymode(source, destination)
    return True


def _macos_app_icon(channel: str) -> Path:
    """Compile the channel's icon into Assets.car (macOS 26+) and Icon.icns (older systems), cached under build/."""
    source = APP_ICON_SOURCES[channel]
    output = ROOT / "build" / "icons" / "macos" / source.stem
    compiled = [output / "Assets.car", output / "Icon.icns"]
    newest_source = max(path.stat().st_mtime_ns for path in source.rglob("*") if path.is_file())
    if all(path.is_file() and path.stat().st_mtime_ns >= newest_source for path in compiled):
        return output

    # actool names the icon after its document, and Info.plist expects "Icon", so compile a copy by that name.
    staged = output / "source" / "Icon.icon"
    if staged.parent.exists():
        shutil.rmtree(staged.parent)
    shutil.copytree(source, staged)
    run(
        "xcrun", "actool", str(staged),
        "--compile", str(output),
        "--output-partial-info-plist", str(output / "partial-info.plist"),
        "--app-icon", "Icon",
        "--platform", "macosx",
        "--target-device", "mac",
        "--minimum-deployment-target", "26.0",
        "--development-region", "en",
        "--enable-on-demand-resources", "NO",
        "--output-format", "human-readable-text",
        "--errors", "--warnings",
    )
    return output


def _macos_info_plist(channel: str) -> Path:
    """The Info.plist with the build's channel under `ElarisChannel`, rewritten only when it changes."""
    with (PACKAGING / "macos" / "Info.plist").open("rb") as source:
        info = plistlib.load(source)
    version = application_version()
    core_version = re.split(r"[-+]", version, maxsplit=1)[0]
    info["CFBundleShortVersionString"] = core_version
    info["CFBundleVersion"] = core_version
    info["ElarisVersion"] = version
    info["ElarisChannel"] = channel
    if channel == "dev":
        # Keep Launch Services from confusing the local development app with an
        # installed release that uses the production bundle identifier.
        info["CFBundleIdentifier"] = f'{info["CFBundleIdentifier"]}.dev'
    output = ROOT / "build" / "macos" / f"Info-{channel}.plist"
    rendered = plistlib.dumps(info)
    if not output.is_file() or output.read_bytes() != rendered:
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(rendered)
    return output


def _macos_bundle_metadata(contents: Path, channel: str) -> bool:
    """Copy the channel's Info.plist and compiled icon into an app's Contents. Returns whether anything changed."""
    icon = _macos_app_icon(channel)
    changed = False
    for source, destination in (
        (_macos_info_plist(channel), contents / "Info.plist"),
        (icon / "Assets.car", contents / "Resources" / "Assets.car"),
        (icon / "Icon.icns", contents / "Resources" / "Icon.icns"),
    ):
        # A different channel's cached icon and plist may predate the current bundle.
        if not destination.is_file() or destination.read_bytes() != source.read_bytes():
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(source, destination)
            changed = True
    return changed


def macos_app_bundle(executable: Path, name: str = "ElarisDev") -> Path:
    """A development .app around the executable. Ladybird's helpers stay in the build tree, which the bridge falls
    back to when no packaged helpers sit beside the executable. Returns the bundled executable."""
    contents = ROOT / "build" / f"{name}.app" / "Contents"
    bundled_executable = contents / "MacOS" / executable.name
    copied = _copy_if_changed(executable, bundled_executable)
    copied |= _macos_bundle_metadata(contents, "dev")
    if copied:
        # Replacing any file in a signed bundle invalidates its signature, and macOS kills the app for that.
        subprocess.run(["codesign", "--force", "--sign", "-", str(contents.parent)], check=True)
        # Launch Services also keys its icon cache on the bundle folder's time, so refresh it with the contents.
        contents.parent.touch()
    return bundled_executable


def macos_release_channel(canary: bool = False) -> str:
    """Return the channel embedded in release packages on either platform."""
    return "canary" if canary else release_channel(application_version())


def _ladybird_macos_tool():
    """Load Ladybird's macOS bundle packager from the pinned engine checkout."""
    spec = importlib.util.spec_from_file_location("ladybird_package_macos_test_bundle", LADYBIRD_MACOS_TOOL)
    if spec is None or spec.loader is None:
        raise SystemExit(f"elaris: Ladybird's macOS packager is missing at {LADYBIRD_MACOS_TOOL}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# What the last full bundle was assembled from: the engine's helpers and Elaris's executable.
RELEASE_BUNDLE_STAMP = ROOT / "build" / "Elaris.app.stamp"


def _bundle_inputs(executable: Path) -> tuple[str, str]:
    """When the engine, including its PDF viewer, and Elaris's executable last changed."""
    helpers = [helper for helper in (LADYBIRD_APP / "Contents" / "MacOS").iterdir() if helper.is_file()]
    # The bundle carries its own copy of the bridge, which must export what the executable was built against.
    helpers += list((ENGINE_BUILD / "lib").glob("libelaris_ladybird.*"))
    helpers.extend((LADYBIRD_APP / "Contents/Resources/ladybird/pdfjs/web").glob("viewer.*"))
    engine = max(helper.stat().st_mtime_ns for helper in helpers)
    return str(engine), str(executable.stat().st_mtime_ns)


def macos_release_bundle(
    executable: Path, channel: str = "stable", *, fresh: bool = False,
    sparkle: tuple[str, str, str] | None = None,
) -> Path:
    """build/Elaris.app with Ladybird's helpers, resources and libraries, relocatable and signed.

    A full assembly copies and verifies every engine library, which takes about half a minute, so it runs only
    when the engine changed. When only Elaris changed, its executable is swapped in and the bundle re-signed;
    when nothing changed, the bundle is reused as is. `channel` picks the icon. Returns the bundled executable.
    """
    if not (LADYBIRD_APP / "Contents" / "MacOS" / LADYBIRD_APP_BINARY).is_file():
        raise SystemExit("elaris: Ladybird's app bundle is missing; run ./elaris build first")
    tool = _ladybird_macos_tool()

    app = ROOT / "build" / "Elaris.app"
    contents = app / "Contents"
    bundled_executable = contents / "MacOS" / executable.name
    fresh = fresh or sparkle is not None or (contents / "Frameworks/Sparkle.framework").exists()
    engine, elaris = _bundle_inputs(executable)
    previous = RELEASE_BUNDLE_STAMP.read_text().split() if RELEASE_BUNDLE_STAMP.is_file() else []
    if not fresh and bundled_executable.is_file() and len(previous) == 2 and previous[0] == engine:
        icon_changed = _macos_bundle_metadata(contents, channel)
        if previous[1] != elaris or icon_changed:
            ui.info("Updating Elaris in Elaris.app…")
            shutil.copy2(executable, bundled_executable)
            tool.fix_rpaths(app)
            tool.resign(app, ENGINE_BUILD)
            app.touch()
            RELEASE_BUNDLE_STAMP.write_text(f"{engine} {elaris}")
        return bundled_executable

    ui.info("Bundling Elaris.app with Ladybird's engine (about 30 seconds)…")
    RELEASE_BUNDLE_STAMP.unlink(missing_ok=True)
    if app.exists():
        shutil.rmtree(app)
    macos = contents / "MacOS"
    macos.mkdir(parents=True)
    shutil.copy2(executable, bundled_executable)
    for helper in (LADYBIRD_APP / "Contents" / "MacOS").iterdir():
        if helper.is_file() and helper.name != LADYBIRD_APP_BINARY:
            shutil.copy2(helper, macos / helper.name)
    shutil.copytree(
        LADYBIRD_APP / "Contents" / "Resources",
        contents / "Resources",
        ignore=shutil.ignore_patterns(*LADYBIRD_APP_ICON_FILES),
    )
    _macos_bundle_metadata(contents, channel)
    if sparkle is not None:
        sdk, feed, key = sparkle
        subprocess.run([
            sys.executable, str(ROOT / "packaging/macos/sparkle.py"), "configure", str(app),
            "--sdk", sdk, "--feed", feed, "--public-key", key, "--version", application_version(),
        ], check=True)

    # Libraries come from the directories the built executables were linked against, which is what dyld searched.
    search_directories = []
    for binary in (executable, macos / LADYBIRD_WEB_CONTENT_HELPER):
        for entry in tool.rpath_entries(binary):
            directory = Path(entry)
            if entry.startswith("/") and directory.is_dir() and directory not in search_directories:
                search_directories.append(directory)
    tool.fix_rpaths(app)
    copied = tool.copy_linked_libraries(app, search_directories)
    tool.fix_rpaths(app)
    tool.resign(app, ENGINE_BUILD)
    tool.verify(app)
    ui.info(f"copied {len(copied)} libraries into {app.name}/Contents/lib")
    RELEASE_BUNDLE_STAMP.write_text(f"{engine} {elaris}")
    return bundled_executable


def _elf_needed(binary: Path) -> list[str]:
    result = subprocess.run(["readelf", "-d", str(binary)], capture_output=True, text=True, check=False)
    if result.returncode:
        detail = (result.stderr or result.stdout).strip()
        raise SystemExit(f"elaris: could not read the libraries {binary} needs: {detail}")
    output = result.stdout
    return re.findall(r"\(NEEDED\)\s+Shared library: \[([^\]]+)\]", output)


def _linux_search_directories() -> list[Path]:
    """The directories the engine's libraries were built into: Lagom's and vcpkg's."""
    directories = [ENGINE_BUILD / "lib", VCPKG_INSTALLED / vcpkg_triplet() / "lib"]
    return [directory for directory in directories if directory.is_dir()]


# Libraries the engine loads with dlopen rather than links, which no binary names as NEEDED: Ladybird's bundled FFmpeg
# (libavcodec-ladybird, libswresample-ladybird and the libavutil-ladybird they link). Without them every page process
# exits at startup and is restarted, so no page ever loads.
LINUX_RUNTIME_LOADED_LIBRARIES = ("*-ladybird.so.*",)


# Libraries left to the system although a build directory has them. Fontconfig reads the system's own configuration in
# /etc/fonts, which only the system's fontconfig is sure to parse: a bundled one of another version warns about every
# file it does not understand and may miss the fonts the system set up. Every desktop has it, and the engine uses none of
# its API newer than the oldest supported distribution.
LINUX_SYSTEM_LIBRARIES = ("libfontconfig.so.1",)

LINUX_ATOMIC_RUNTIME = "libatomic.so.1"


def _linux_atomic_runtime() -> Path:
    # libatomic comes from the native GCC toolchain, not Lagom or vcpkg.
    # Resolve only this SONAME; copying arbitrary system libraries would make the bundle less portable.
    if shutil.which("gcc") is not None:
        result = subprocess.run(
            ["gcc", f"-print-file-name={LINUX_ATOMIC_RUNTIME}"], capture_output=True, text=True, check=False
        )
        path = Path(result.stdout.strip())
        if result.returncode == 0 and path.is_absolute() and path.is_file():
            return path
    raise SystemExit(f"elaris: {LINUX_ATOMIC_RUNTIME} is required for the bundle; install the native GCC runtime")


def _runtime_loaded_libraries(search_directories: list[Path]) -> list[Path]:
    """The sonames of the dlopen-loaded libraries, as the build directories hold them."""
    found: dict[str, Path] = {}
    for directory in search_directories:
        for pattern in LINUX_RUNTIME_LOADED_LIBRARIES:
            for path in directory.glob(pattern):
                soname = re.match(r".*?\.so\.\d+", path.name)
                if soname and soname.group(0) == path.name:
                    found.setdefault(path.name, path)
    return list(found.values())


def _copy_linux_libraries(binaries: list[Path], library_directory: Path) -> list[str]:
    """Copy each library the binaries need that a build directory has, transitively, along with the libraries the
    engine loads at runtime. Libraries the system provides (the C library, libstdc++, the graphics stack) are left to
    the system."""
    search_directories = _linux_search_directories()
    library_directory.mkdir(parents=True, exist_ok=True)
    copied: list[str] = []
    pending = list(binaries)
    for source in _runtime_loaded_libraries(search_directories):
        destination = library_directory / source.name
        if not destination.exists():
            shutil.copyfile(source.resolve(), destination)
            shutil.copymode(source.resolve(), destination)
            copied.append(source.name)
        pending.append(destination)
    seen = {binary.resolve() for binary in pending}
    while pending:
        binary = pending.pop()
        for name in _elf_needed(binary):
            if name in LINUX_SYSTEM_LIBRARIES:
                continue
            destination = library_directory / name
            if name == LINUX_ATOMIC_RUNTIME:
                # Use the compiler's runtime rather than resolving relative to the build working directory.
                source = destination if destination.is_file() else _linux_atomic_runtime()
            else:
                source = next((directory / name for directory in search_directories if (directory / name).is_file()), None)
                if source is None:
                    continue
            if not destination.exists():
                shutil.copyfile(source.resolve(), destination)
                shutil.copymode(source.resolve(), destination)
                copied.append(name)
            if destination.resolve() not in seen:
                seen.add(destination.resolve())
                pending.append(destination)
    return copied


def _write_linux_atomic_notice(prefix: Path) -> None:
    notice_dir = prefix / "share" / "licenses" / "libatomic"
    notice_dir.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(ROOT / "LICENSE", notice_dir / "GPL-3.0.txt")
    shutil.copyfile(LINUX_ASSETS / "libatomic-notice.txt", notice_dir / "NOTICE.txt")
    # On the Ubuntu release baseline, also ship the distro's copyright and exact source package information.
    copyright_file = Path("/usr/share/doc/libatomic1/copyright")
    if copyright_file.is_file():
        shutil.copyfile(copyright_file, notice_dir / "package-copyright.txt")
        if shutil.which("dpkg-query") is not None:
            package = subprocess.run(
                ["dpkg-query", "-W", "-f=${source:Package} ${source:Version}", "libatomic1"],
                capture_output=True, text=True, check=False,
            )
            if package.returncode == 0 and package.stdout.strip():
                (notice_dir / "source-package.txt").write_text(package.stdout.strip() + "\n")


def _install_linux_icons(prefix: Path, channel: str) -> None:
    source = "icons-dev" if channel in ("dev", "canary") else "icons"
    shutil.copytree(LINUX_ASSETS / source, prefix / "share/icons", dirs_exist_ok=True)


def linux_prefix_bundle(executable: Path, prefix: Path, channel: str, *, fresh: bool = False) -> Path:
    """A prefix tree (bin/, lib/, libexec/, share/) that copying into ~/.local or /usr installs whole.

    Ladybird's layout is what its helpers search: they live in libexec/, their resources in share/Lagom, and each
    binary finds the libraries in ../lib through its RUNPATH. Returns the installed executable.
    """
    if not (ENGINE_BUILD / "libexec" / LADYBIRD_WEB_CONTENT_HELPER).is_file():
        raise SystemExit("elaris: Ladybird's helper processes are missing; run ./elaris build first")
    if shutil.which("patchelf") is None:
        raise SystemExit("elaris: patchelf is required to bundle Linux libraries; install it and rerun ./elaris bundle")

    installed = prefix / "bin" / executable.name
    helpers = sorted(path for path in (ENGINE_BUILD / "libexec").iterdir() if path.is_file())
    library_directory = prefix / "lib"
    if not fresh and _linux_engine_key() == _read_stamp(LINUX_BUNDLE_STAMP) and installed.parent.is_dir():
        # The engine did not change, so the prefix stays and only Elaris's executable and any libraries it newly needs
        # are refreshed. Its helpers and resources are the same files as before.
        shutil.copy2(executable, installed)
        _copy_linux_libraries([installed], library_directory)
    else:
        # Assembled from scratch, so no stale library or helper survives an engine rebuild. The stamp goes first, so an
        # interrupted assembly cannot pass for a complete one.
        LINUX_BUNDLE_STAMP.unlink(missing_ok=True)
        if prefix.exists():
            shutil.rmtree(prefix)
        installed.parent.mkdir(parents=True)
        shutil.copy2(executable, installed)
        (prefix / "libexec").mkdir()
        for helper in helpers:
            shutil.copy2(helper, prefix / "libexec" / helper.name)
        _copy_linux_libraries([installed, *(prefix / "libexec" / helper.name for helper in helpers)], library_directory)

        shutil.copytree(ENGINE_BUILD / "share" / "Lagom", prefix / "share" / "Lagom")
        applications = prefix / "share" / "applications"
        applications.mkdir(parents=True)
        shutil.copy2(LINUX_ASSETS / f"{APP_ID}.desktop", applications / f"{APP_ID}.desktop")
        LINUX_BUNDLE_STAMP.parent.mkdir(parents=True, exist_ok=True)
        LINUX_BUNDLE_STAMP.write_text(_linux_engine_key())

    # A warm prefix can switch channels without rebuilding the engine.
    _install_linux_icons(prefix, channel)
    run_path = {installed: "$ORIGIN/../lib"}
    run_path.update({prefix / "libexec" / helper.name: "$ORIGIN/../lib" for helper in helpers})
    run_path.update({library: "$ORIGIN" for library in library_directory.iterdir() if library.is_file()})
    for binary, origin in run_path.items():
        subprocess.run(["patchelf", "--set-rpath", origin, str(binary)], check=True)
    if (library_directory / LINUX_ATOMIC_RUNTIME).is_file():
        _write_linux_atomic_notice(prefix)
    _verify_linux_prefix(prefix)
    return installed


# What the last full Linux prefix was assembled from. A matching key lets the next bundle skip the engine copy.
LINUX_BUNDLE_STAMP = ROOT / "build" / "linux" / "Elaris.stamp"


def _read_stamp(path: Path) -> str:
    return path.read_text() if path.is_file() else ""


def _linux_engine_key() -> str:
    """The engine's dependency fingerprint and when its helpers, bridge and PDF viewer last changed."""
    helpers = [path for path in (ENGINE_BUILD / "libexec").iterdir() if path.is_file()]
    helpers.extend((ENGINE_BUILD / "share/Lagom/ladybird/pdfjs/web").glob("viewer.*"))
    bridge = list((ENGINE_BUILD / "lib").glob("libelaris_ladybird.*"))
    newest = max((path.stat().st_mtime_ns for path in helpers + bridge), default=0)
    return f"{engine.dependencies_fingerprint()} {newest}"


def _verify_linux_prefix(prefix: Path) -> None:
    """Fail if a binary's RUNPATH still names the build tree, since the bundle must run from anywhere."""
    for binary in sorted(path for path in prefix.rglob("*") if path.is_file() and not path.is_symlink()):
        if subprocess.run(["readelf", "-h", str(binary)], capture_output=True).returncode != 0:
            continue
        output = subprocess.run(["readelf", "-d", str(binary)], capture_output=True, text=True).stdout
        for runpath in re.findall(r"\((?:RUNPATH|RPATH)\)\s+Library (?:runpath|rpath): \[([^\]]*)\]", output):
            if any(entry.startswith("/") for entry in runpath.split(":")):
                raise SystemExit(f"elaris: {binary.relative_to(prefix)} still has an absolute RUNPATH: {runpath}")
