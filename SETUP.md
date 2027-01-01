# Development setup

These steps build Elaris from source. To try the public beta without compiling it, follow the [install guide](docs/install.md).

**Already set up?** Use `./elaris build --fast` to compile the debug browser without launching it. It uses a current local Ladybird or a verified prebuilt runtime and stops if neither is available. Use `./elaris build --ui` for interface work, `./elaris build --ladybird` for just the engine and bridge, or `./elaris build` to compile both from source.

## 1. Install the bootstrap tools

You need Git and Python 3.9 or newer before `./elaris` can run.

- **macOS, interface only:** Install Apple's command-line tools with `xcode-select --install`. You don't need Homebrew or the full Xcode app.
- **macOS, full browser:** Install full Xcode 26 or newer and select it with `xcode-select`. Install [Homebrew](https://brew.sh/) if compiling Ladybird locally. If you still need Git or Python, run `brew install git python`.
- **Linux:** If Git or Python is missing, install it with apt, dnf, pacman, or zypper. Debian and Ubuntu: `sudo apt-get install git python3`. Package installation may ask for your sudo password.

If your default Python is too old, set `ELARIS_PYTHON` to the path of a newer interpreter when running the launcher.

## 2. Choose what to run

```sh
git clone https://github.com/obliqueco/elaris.git
cd elaris
```

**Not sure where to start?** For tabs, the sidebar, settings or the component gallery, start with the interface. For real websites, navigation or engine changes, use the full browser.

Preview either route before installing anything. The preview shows what setup would do on this host, including system packages and possible repository changes. It does not ask for sudo, install Rust, fetch Ladybird or start a build. Remove `--dry-run` to apply it.

```sh
./elaris setup --ui --run --dry-run
./elaris setup --run --dry-run
```

| I want to… | Command |
| --- | --- |
| Build and launch the interface without the web engine | `./elaris setup --ui --run` |
| Build and launch the full browser | `./elaris setup --run` |
| Prepare the interface dependencies without building | `./elaris setup --ui` |
| Prepare the full dependencies without building | `./elaris setup` |

The interface route installs the Rust toolchain and any needed UI system packages, without checking out or compiling Ladybird. For the full browser, only `setup --run` tries a compatible local or prebuilt engine before asking to compile Ladybird. Bare `setup` and `setup --build` go straight to source prerequisites and initialize the pinned Ladybird submodule without that prompt. On supported Linux distros, native package installation uses apt, dnf, pacman, or zypper. UI setup skips the package manager if the compiler, desktop libraries and Rust bootstrap prerequisites are already present. Local development doesn't need an Apple account, signing credentials, or a notarization run.

Use `--build` instead of `--run` to prepare and build without opening a window, for example `./elaris setup --ui --build` or `./elaris setup --build`. The first full build downloads dependencies and can take a while. Both routes need internet access for first-time setup. Subsequent launches:

```sh
./elaris run --ui
./elaris run https://example.com
```

### Work on the UI with real web pages

With [GitHub CLI](https://cli.github.com/) signed in to github.com and read access to Actions artifacts, use:

```sh
./elaris setup --run       # first time
./elaris run               # after editing Elaris
./elaris build --fast      # compile without launching or rebuilding Ladybird
```

A compatible Ladybird already built locally is used first, even if your Rust UI changed. Otherwise, a matching
download lets you build only the Rust app locally. The downloads contain the pinned bridge, helpers and
resources from a successful [main build](docs/release.md#building-ladybird-separately), not a downloaded copy of Elaris.
Linux needs x86-64 or arm64, glibc 2.39+ and the runtime's system libraries. Apple Silicon needs macOS 26 or
newer, at least the producer's macOS version. Keep Xcode selected for app icons and local ad-hoc signing.
The CLI never prompts for GitHub credentials. A verified engine in `build/dev-engines/` works offline for up
to seven days from the actual native build, not from any later artifact upload. UI-only edits do not invalidate it.

Without a fresh match, `build --fast` stops instead of starting an engine build. Run `./elaris setup --build` to install prerequisites and build both from source, or `./elaris build` if the prerequisites are already installed.

`setup --run` and `run` ask before compiling Ladybird. This is expected on a feature branch that
changes native inputs before a matching build exists on main. The default answer is no. Noninteractive runs
never start the build unless you explicitly allow it:

```sh
./elaris setup --run --build-ladybird
```

Use `ELARIS_PREBUILT_ENGINE=0` to skip both downloads and verified cached engines. The CLI still reuses a
compatible local source build, or asks before compiling if none exists. A cache refresh leaves previous
generations intact for active launches. To reclaim space, close development builds and remove
`build/dev-engines/` when no setup, build or run is in progress. Local engine builds
are never overwritten by an artifact download. Bare `setup`, `setup --build`, `build`,
`run --release` and `bundle` retain their source workflows. `--ui` never downloads an engine
or prompts for a native build.

### Using T3 Code

The repository's `t3.json` sets up new [T3 Code](https://t3.codes) worktrees for interface work, without checking out Ladybird. Once per computer:

1. Run `./elaris setup --ui` in your clone. The T3 Code setup action does not install system packages.
2. In T3 Code, open **Settings → Projects → Elaris → Actions** and select **UI setup** from **Import scripts**. Until you do, new worktrees are not set up automatically.
3. Open **Import scripts** again and select **Check**.

This adds two actions:

- **UI setup** runs when T3 Code creates a worktree, and the agent waits for it to finish. T3 Code skips it when an agent without Full access creates the worktree, so run it yourself in that case.
- **Check** runs `./elaris check` when you choose it.

For engine work, run `./elaris setup` in that worktree.

### If setup stops

- Run `./elaris doctor --ui` for the interface or `./elaris doctor` for the full browser. Fix **FAIL** items first. Warnings such as missing hot reload tools do not block a normal build.
- On macOS, check the selected developer directory with `xcode-select -p`. For the full browser, select full Xcode rather than Command Line Tools: `sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer` if Xcode is installed there.
- On Linux, the interface needs both `xkbcommon` and `wayland-client` discoverable via `pkg-config`. Rerun `./elaris setup --ui` to install missing packages, or check `PKG_CONFIG_PATH` for a custom installation. For a full build blocked by an old Qt, use [Docker](#linux-in-docker).
- No Rust yet? You can still run `./elaris check --list` and `./elaris check --only ui-source` from a fresh clone.

### Windows (experimental)

With Rust and the MSVC build tools installed, run `cargo run --locked` from the repository root for the UI preview. Move the pointer to the top edge to reveal the custom toolbar. To restore the native Windows title bar, choose Settings → Advanced → Window frame → System and restart. Debug builds keep settings and profiles under `%LOCALAPPDATA%\Elaris\development`. Set `ELARIS_DATA_DIR` to an absolute path to use a different directory.

The native Ladybird build is experimental on x64 Windows. Use an x64 Visual Studio Developer PowerShell with Clang-CL, CMake, Ninja, Python, Git, GNU patch, pkg-config and rustup on `PATH`. See [Ladybird's Clang-CL instructions](vendor/ladybird/Documentation/BuildInstructionsLadybird.md#clang-cl). The build tree needs directory symlinks and permission to run Cargo build scripts.

```powershell
git submodule update --init vendor/ladybird
python tools/cli.py build --ladybird --jobs 4
python tools/cli.py run --release --jobs 4
```

The `--ladybird` build uses the pinned sources with the bridge patches. The launcher adds the build and vcpkg DLL directories to the process search path. To run the UI independently, use `python tools/cli.py run --ui --release`.

### Updating an existing checkout

In a Git clone, `./elaris setup` uses worktree-scoped Git config (`extensions.worktreeConfig`) when needed so submodule recursion is configured per worktree rather than across all linked worktrees (leaving bare-repository and `core.worktree` checkouts untouched). Full-engine setup sets `submodule.recurse=true` for that worktree unless you already configured it, keeping initialized submodules such as Ladybird at the pinned revision on pulls and branch switches. When Ladybird is uninitialized (such as `--ui` or prebuilt-engine setups) and `submodule.recurse=true` is inherited, setup sets `submodule.recurse=false` for that worktree so branch switches or pulls across Ladybird pin updates do not fail or populate `vendor/ladybird`; a later full setup turns automatic updates back on unless you explicitly opted out. To opt out per worktree (on non-bare, non-`core.worktree` clones), run `git config extensions.worktreeConfig true` followed by `git config --worktree submodule.recurse false`; if you are opting out after a UI setup before running a full setup, also run `git config --worktree --unset elaris.submoduleRecurseManaged` (or set `submodule.recurse false` after the full setup). Setting `submodule.recurse true` only sticks once Ladybird is initialized.

If you set up before this change or disabled automatic updates, sync Ladybird explicitly after pulling. A stale checkout can cause bridge compilation errors.

```sh
git pull --recurse-submodules
./elaris setup --skip-system-deps
```

### Already have the system packages?

Use `./elaris setup --skip-system-deps` with the same interface, build, or launch flags. This skips system package installation, not the remaining toolchain and project setup.

Full native setup verifies CMake 3.30+ and, on Linux, Qt 6.10+. Debian and Ubuntu full setup can add the signed LLVM apt repository and, on Ubuntu with older CMake, Kitware's signed apt repository. If your distro ships an older Qt, use Docker below or install a newer Qt development kit and point setup to it:

```sh
export CMAKE_PREFIX_PATH="$HOME/Qt/6.10.0/gcc_64"
export PKG_CONFIG_PATH="$CMAKE_PREFIX_PATH/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
./elaris setup --skip-system-deps
```

If you provision dependencies yourself, see [Ladybird's build requirements](https://github.com/LadybirdBrowser/ladybird/blob/master/Documentation/BuildInstructionsLadybird.md) and select versions compatible with the pinned revision. Full Linux builds require Vulkan DMA-BUF support, DRM development files and `glslangValidator` (`glslang-tools` on Debian/Ubuntu, `glslang` on Arch, Fedora and openSUSE). After installing missing packages, rerun `./elaris setup --build`. UI-only builds don't need the shader compiler.

Desktop web pages require a hardware Vulkan driver with DMA-BUF sharing. Software Vulkan alone is not enough. Native settings still work without it. See [Linux page frames](docs/performance/webview.md#linux-untested-on-a-gpu) to check which path your desktop is using.

### Linux window controls

On Linux, move the pointer to the top edge to reveal Elaris's custom toolbar. Set `ELARIS_LINUX_TITLEBAR=always` to keep it visible. Tiling window managers default to system decorations instead. Change this under Settings → Advanced → Window frame (restart required), or override it with `ELARIS_LINUX_DECORATIONS=system` or `ELARIS_LINUX_DECORATIONS=elaris`.

## Linux in Docker

Install and start Docker first. You can run these on macOS or Linux:

| Command | What it does |
| --- | --- |
| `./elaris desktop` | Open the interface only in a lightweight Linux desktop. No web engine. |
| `./elaris linux-ui [URL]` | Build and open the full browser in a Linux desktop. |
| `./elaris linux-build` | Build the full Linux browser without opening a desktop. |
| `./elaris linux-test` | Run the Rust, bridge and bundled-browser checks. Results go to `linux-test-results/`. |

For `desktop` or `linux-ui`, open the local viewer URL printed in the terminal. Don't expose the viewer beyond your machine. Restart the command to see source edits. Docker build outputs are kept separate from native outputs.

The `linux-*` commands accept `--arch amd64` (x86_64) or `--arch arm64`; the default is the host architecture. Emulating amd64 on Apple Silicon is slow. These virtual desktop checks do not replace testing native desktop or GPU behavior.

For editor integration, open the repository as a [Dev Container](.devcontainer/devcontainer.json), then use `./elaris check` or `./elaris build` inside it.

## Useful commands

| Command | What it does |
| --- | --- |
| `./elaris doctor [--ui]` | Check this machine for what development needs and say how to fix anything missing. |
| `./elaris check --fast` | The quick checks: formatting, type checking, architecture boundaries, source rules and CLI tests. No Clippy or test suites. |
| `./elaris check` | Everything above plus Clippy, the browser tests and the Elaris UI tests. Runs on the pinned Rust toolchain, as CI does. |
| `./elaris check --ci` | What CI runs on this machine, adding the C++ formatting and Ladybird patch checks when their tools are present. |
| `./elaris check --only fmt tests` | Just the named steps. `./elaris check --list` shows them. |
| `./elaris format` | Format Rust and Elaris-owned C++ code. |
| `./elaris run --ui --onboarding` | Quit Elaris first, then replay setup once with your current settings. On macOS this includes the first-launch animation and music unless Reduce Motion is on. Changes and imports are saved. Omit `--ui` for the full browser. |
| `./elaris run --ui --gallery` | Open the [component gallery](docs/ui-design.md#component-gallery) instead of the browser. No engine needed. |
| `./elaris shots [--gallery] [--only NAME]` | Capture screenshots of browser surfaces and compare them with an earlier set. See [UI design](docs/ui-design.md#screenshots-and-comparisons). |
| `./elaris build` | Build Ladybird's browser runtime and Elaris without launching; bridge test executables are skipped. |
| `./elaris build --rust` / `--ladybird` | Build just the interface or just Ladybird and the bridge, respectively. |
| `./elaris engine build --tests` | Also build the C++ bridge test executables when you need to run them locally. |
| `./elaris run --release` | Build and launch the optimized full browser. |
| `./elaris run --ui --linux-ui` | Preview the Linux layout without the engine. Not a test of Linux-specific behavior. |
| `./elaris bench` | Run the native UI integration benchmarks. |
| `./elaris clean` | Remove build outputs. Add `--rust` or `--ladybird` to narrow what is cleaned. |
| `./elaris clean --stale --days 1` | Remove only Cargo incremental caches nothing has used for a day. They grow without bound as flags change. |
| `./elaris engine status` | See the pinned Ladybird revision and build status. |

`./elaris build --ui` and `cargo build --locked` share the debug build. On macOS the launcher keeps Apple's implicit Python SDK paths out of debug Cargo commands and respects explicit compiler settings. `./elaris run --linux-ui` shares intermediate files but keeps its executable under `target/linux-ui/`, separate from the normal executable.

Builds preserve Cargo’s cache by default. Preview old incremental caches with `./elaris clean --stale --dry-run`. To opt back into a 10% chance of a full clean once `target/` reaches 50 GiB, set `ELARIS_AUTO_CLEAN_CHANCE=0.1`.

`./elaris build --ladybird` skips unchanged dependency and configure steps and lets Ninja check which targets need rebuilding.

### Logging

Elaris writes its own warnings and errors to stderr as `[seconds] LEVEL subsystem: message`. Nothing is sent anywhere, and messages never contain page addresses, titles or search text. Set `ELARIS_LOG` to see more or less:

```sh
ELARIS_LOG=debug ./elaris run --ui                # everything at debug and above
ELARIS_LOG=warn,engine=trace,storage=debug ./elaris run   # a default, then per-subsystem levels
ELARIS_LOG=off ./elaris run                       # silence
```

Subsystems are `storage`, `engine`, `browser`, `lifecycle`, `platform`, `commands` and `ui`. Add `-v` to `./elaris run` to stream the application's output; without it a macOS bundle run writes to `build/elaris-run.log`.

Pass `--jobs N` to `setup --build`, `setup --run`, `engine build`, `build`, `run`, or a `linux-*` command. Otherwise Cargo respects `CARGO_BUILD_JOBS`, then both Cargo and Ladybird use `ELARIS_JOBS` or one job per available CPU, capped at one per 3 GiB of memory and 12 jobs total. Linux also caps jobs using available memory at the start of each build. The cap falls to four when detection fails or Linux uses legacy cgroups. Docker commands default to four jobs. Use `./elaris --verbose build` to stream full output. Interactive build steps save their output to `build/logs/`.

### Faster development builds

Install `sccache` for Rust and `ccache` for C++ on your PATH. Their per-user caches serve branches and worktrees while each checkout keeps its own build outputs. Check reuse with `sccache --show-stats` and `ccache -s`. Incremental Rust crates still use Cargo's local artifacts. Linux development builds prefer `mold` when `ld.mold` is available. macOS uses the default Xcode linker. Explicit Rust wrapper and flag environment variables take precedence.

After a local engine build, `./elaris build` skips native compilation when the pinned revision, dependencies, configuration, runtime files and Ninja dry run are current. Use `./elaris build --fast` to rule out a source build entirely.

For optional distributed C++ compilation, install `distcc` locally and on a trusted SSH host with a matching compiler, target and CPU features. Verify SSH access and that the remote shell can find `distccd`. For example, run `DISTCC_HOSTS="user@builder/4 localhost/2" ./elaris build --ladybird --jobs 6`. Cache misses can send preprocessed source to that host. Leave `DISTCC_HOSTS` unset for local builds. Rust compilation and linking stay local with this setup.

For an isolated full-browser test, keep the [Space catalog and container data](docs/profiles-spaces-containers-plan.md) and Ladybird's storage in the same temporary directory. The explicit Ladybird directory override protects the test even if your shell already points Ladybird elsewhere:

```sh
data_dir="$(cd "$(mktemp -d)" && pwd -P)"
ELARIS_DATA_DIR="$data_dir" \
ELARIS_LADYBIRD_PROFILE_DIR="$data_dir/profile" \
./elaris run https://example.com
```

Plain `cargo run` also builds the interface only. `./elaris hot` supports compatible UI function-body edits under `src/ui/` without restarting the process. It needs Dioxus CLI 0.7.10 (`dx`) and Python 3.11+; use `--patch 'src/app/mod.rs'` to include another file.

See the [bridge guide](bridge/README.md) for C++ and engine checks, or the [release guide](docs/release.md) for packaging.

### Native ARM64 Linux

On an ARM64 Linux host, install the same Linux development dependencies as on x86_64 and
run `./elaris setup` followed by `./elaris bundle`. The CLI selects the native architecture.
For AppImage packaging, use the aarch64 AppImage tool and keep the build and cache on the
same architecture. See the [release guide](docs/release.md) for the disposable updater
fixture and the required FUSE and graphics validation.
