# Elaris Flatpak test bundle

This builds a **local test bundle** from a trusted Linux release prefix, without rebuilding Ladybird.
It uses the existing desktop ID, `org.elarisbrowser.Elaris`, and the `test` branch. It does not publish anything.

Use a disposable Linux user account or VM. Flatpak keeps app data separate from the native install, but
all Flatpak branches with the same app ID share that data. A side-by-side public test build would
need a distinct app ID; the `test` branch alone is not isolation.

On native x86-64 or ARM64 Linux, use an existing tested release prefix for that architecture. With
Flatpak and Python 3 installed:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.freedesktop.Sdk//26.08 org.freedesktop.Platform//26.08
packaging/linux/flatpak/build-test-bundle.sh build/linux/Elaris Elaris-test.flatpak
flatpak install --user ./Elaris-test.flatpak
flatpak run --user --branch=test org.elarisbrowser.Elaris
```

Replace `build/linux/Elaris` with your prefix if needed. The SDK is only needed when building.
Run `packaging/linux/flatpak/smoke-fixture.sh` to test the export, install and launch path with a
small native executable. It installs the runtime into a temporary Flatpak store.

Before distribution, install and run a real browser build on both architectures. Verify live HTTPS,
working renderer and network helpers with their own sandboxes intact, GPU rendering and fallback,
audio, downloads, and default browser links. Confirm the Flatpak profile persists when upgrading and
reopening; it does not import or overwrite the standard Linux profile. Do not work around a launch
failure by disabling Ladybird’s sandbox or granting broad host filesystem or D-Bus permissions.

A standalone bundle does not provide automatic Elaris updates. A release should use a signed Flatpak
remote; Flathub is another option once there is an offline, source-built manifest. The pinned
Ladybird source tree’s `Meta/CMake/flatpak/org.ladybird.Ladybird.json` is a starting point for the
dependency modules, not an Elaris build manifest. Do not submit this binary-prefix bundle to
Flathub. Neither distribution path should use the AppImage updater.
