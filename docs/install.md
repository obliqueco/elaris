# Installing Elaris

Elaris is in public beta. From [GitHub Releases](https://github.com/obliqueco/elaris/releases),
download the package for your system and its matching `.sha256` file. If you're upgrading
from a private alpha, install the beta manually. Alpha builds won't update to it automatically.
To build from source, see [development setup](../SETUP.md).

Before opening the package, verify it against the matching `.sha256` file. Replace `your-package.sha256`
with the checksum filename and run the command in the directory containing both files:

- macOS: `shasum -a 256 -c your-package.sha256`
- Linux: `sha256sum -c your-package.sha256`

## macOS (Apple Silicon)

Requirements: macOS 14.4 or newer on an Apple Silicon Mac. Intel Macs are not supported.

1. Open `Elaris-<version>-macos-arm64.dmg`.
2. Drag **Elaris** into **Applications**.
3. Open Elaris from Applications. On a signed and notarized build, macOS may ask you to confirm the first launch.
   If macOS blocks a build that was distributed as signed, stop and report the warning and package filename.
   Older unsigned test builds do not use [the macOS signing workflow](macos-signing.md).

## Linux (x86-64 and ARM64)

Requirements: a 64-bit Linux desktop with glibc 2.39 or newer and a Vulkan driver (the system's GPU driver or Mesa).
Run `uname -m` and choose the package and checksum ending in the matching architecture:

- `x86_64`: use `Elaris-<version>-linux-x86_64.AppImage` or the `x86_64` tarball.
- `aarch64`: use `Elaris-<version>-linux-aarch64.AppImage` or the `aarch64` tarball.

In the commands below, replace `<version>` with the version in your filename (without the tag's leading `v`).

### Linux packages

Choose the `.deb` or `.rpm` matching `uname -m`. Verify its checksum above,
then run the command for **one** format in the download directory:

```sh
# Ubuntu 24.04
sudo apt install "./Elaris-<version>-linux-$(uname -m).deb"

# Fedora 44
sudo dnf install "./Elaris-<version>-linux-$(uname -m).rpm"
```

Launch **Elaris** from the desktop menu or run `elaris`. Flatpak is deferred.

Standalone files do not subscribe you to a repository. Quit the browser and repeat the
same install command with the newer file to upgrade. If you've configured the
[signed package repository](update-publication.md#linux-package-repositories), use
`sudo apt update && sudo apt install --only-upgrade elaris` or `sudo dnf upgrade elaris`. Automatic scheduling follows
your system's update settings. The AppImage updater never replaces these installs.

### Search from rofi

Use this shortcut only when Elaris is closed and you intend to start a search instead of
restoring your full session. While Elaris is running, use its address bar.

With rofi installed and `elaris` on your desktop's `PATH`, save this as
`~/.local/bin/elaris-search` and make it executable (`chmod +x ~/.local/bin/elaris-search`).
Bind that script to a shortcut in your window manager, or run it directly:

```sh
#!/bin/sh
query=$(rofi -dmenu -p 'Search in Elaris' -format s </dev/null) || exit 0
case $query in *[![:space:]]*) ;; *) exit 0 ;; esac
exec elaris "$query"
```

For an AppImage without an `elaris` command, replace the last line with the path to your
executable, for example `exec "$HOME/.local/opt/elaris/Elaris.AppImage" "$query"`.
The quotes keep a multi-word query together. Escape or an empty/whitespace-only query does
nothing. Elaris interprets the argument like an address-bar entry: a URL navigates directly,
while a search uses the configured engine. Launching with an argument restores persistent
(pinned) tabs rather than the full previous session.

Tested on the v0.4.0 x86-64 AppImage in extracted mode: both a cold launch and a second
invocation sent the complete query to a configured search engine. However, the second invocation
opened another browser process and window instead of adding a tab to the existing window. The
saved session after closing both windows contained only the first search. Avoid concurrent
launches until Elaris can hand the query to the running instance.

### MP4 video playback

If WebM plays but an unprotected MP4 won’t start, check the system codecs. Codecs decode audio
and video but don’t decrypt [protected streams](#protected-streaming).

Elaris includes VP9 and AV1 decoders but uses the system FFmpeg library (`libavcodec` 60–63)
for H.264 video and AAC audio.
The `.deb` and `.rpm` recommend this library, so APT and DNF normally install it automatically.

For an AppImage, tarball, older release or install without recommended packages, run the command
for your distribution, then quit and reopen Elaris:

```sh
# Ubuntu 24.04
sudo apt install libavcodec60

# Fedora 44
sudo dnf install libavcodec-free
```

### Guided AppImage install (public beta and stable)

> **For v0.1.0, [install the AppImage manually](#appimage).** The guided installer
> skips beta releases unless GitHub marks them as prereleases. [v0.1.0](https://github.com/obliqueco/elaris/releases/tag/v0.1.0)
> was published without that flag.

On supported x86-64 and ARM64 Linux desktops, the installer downloads the matching
AppImage without sudo and places it at `~/.local/opt/elaris/Elaris.AppImage`. It
requires Python 3.8+, glibc 2.39+, working FUSE and an accessible `/dev/fuse`.
Use a user-owned local filesystem that supports atomic file replacement. Each component of
`~/.local/opt/elaris` must be a real directory you own, not a symlink. You need write and
search (execute) permission. Group or other write permission and special mode bits
(setuid, setgid, or sticky) are not allowed. The existing Vulkan requirement still applies.

Paste this single command into your Linux terminal. It needs `curl` and `sha256sum` as well
as the requirements above. It downloads a pinned installer into a temporary directory,
checks its SHA-256, runs it without sudo, and removes the temporary files.

```sh
sh -c 'set -eu; d=$(mktemp -d); cleanup() { rm -rf -- "$d"; }; trap cleanup 0; cd "$d"; curl -fsS --proto =https -H "Accept: application/vnd.github.raw+json" "https://api.github.com/repos/obliqueco/elaris/git/blobs/a176d9baba53830ca51d3cee4a00b4239fd0d967" -o install.sh; printf "%s  install.sh\n" "8995d70c75e27e35baee88edb2a04d6fa2b455facc4ca2a0821096ddde03ec85" | sha256sum -c -; sh install.sh "$@"' sh
```

The command installs the newest stable release if one exists, otherwise the newest public beta.
It refuses drafts, mutable releases, alpha and canary. If no public beta or stable release is
available, it exits without installing. Stable builds skip beta updates.
[Read the installer source](https://github.com/obliqueco/elaris/blob/main/packaging/linux/install-elaris.sh) if you want to inspect it before running the command.

<!-- When changing the downloaded installer, update both its pinned blob ID and SHA-256 here. -->

Launch the full path printed after installation. The script does not launch the
browser, overwrite an existing AppImage, edit the desktop menu, or use a background
update service. On a release with the signed updater enabled, use **Settings →
About** to check for updates or enable automatic downloads. Later updates use Elaris's
signed TUF metadata, not this script. Launching in extracted mode does not support
automatic replacement. If you cannot use FUSE, use the manual instructions below.

The first download trusts HTTPS to GitHub and checks the binary against its immutable
release's SHA-256 and size. That bootstrap checksum is not an independent publisher
signature. The embedded TUF trust root protects later in-app updates.

### AppImage

From the directory containing the AppImage, make it executable, then run it:

```sh
package="Elaris-<version>-linux-$(uname -m).AppImage"
chmod +x "$package"
"./$package"
```

The AppImage includes the browser, engine, and bundled libraries. Current builds use a
statically linked AppImage runtime; some older AppImages may need your distro's FUSE 2
compatibility library. If you cannot mount the AppImage, launch the same file with
`APPIMAGE_EXTRACT_AND_RUN=1` set, or use the tarball below. Extraction disables the in-app
updater.

### Tarball

1. Extract the archive into a separate application directory, outside your browser data folder.

   ```sh
   install_root="$HOME/.local/opt"
   mkdir -p "$install_root"
   tar -xzf "Elaris-<version>-linux-$(uname -m).tar.gz" -C "$install_root"
   ```

2. Launch the browser:

   ```sh
   "$HOME/.local/opt/Elaris/bin/elaris"
   ```

3. Optional: add the terminal command and desktop entry.

   ```sh
   install_dir="$HOME/.local/opt/Elaris"
   data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
   mkdir -p "$HOME/.local/bin" "$data_home/applications" "$data_home/icons"
   ln -sf "$install_dir/bin/elaris" "$HOME/.local/bin/elaris"
   cp "$install_dir/share/applications/org.elarisbrowser.Elaris.desktop" "$data_home/applications/"
   cp -R "$install_dir/share/icons/." "$data_home/icons/"
   ```

   The desktop entry runs `elaris` from your desktop session's `PATH`. Make sure that `$HOME/.local/bin` is
   on that path before launching from the application menu. If it isn't, use the direct command in step 2.

The archive still uses the system's C library, C++ runtime and graphics stack. Your browser data stays in
`${XDG_DATA_HOME:-$HOME/.local/share}/elaris` for new installs, separate from the install. Existing
data in the uppercase `Elaris` directory stays there. Leave your data directory in place when
upgrading or moving the browser.

## Protected streaming

Elaris doesn’t support DRM-protected subscription streams on macOS or Linux. A generic
playback error alone doesn’t tell you whether DRM is the cause.

Sites can detect Encrypted Media Extensions (EME), but Ladybird recognizes only the Clear Key
system and can’t create media keys for playback.

The platform or browser package must also provide a licensed content decryption module (CDM)
that the service accepts. Elaris doesn’t ship one.
