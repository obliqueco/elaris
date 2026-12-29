<div align="center">
  <img src="assets/brand-kit/logo/logo-color.svg" alt="" width="112" />
  <h1>elaris</h1>
  <p><strong>A cross-platform browser written in Rust, powered by <a href="https://ladybird.org/">Ladybird</a>.</strong></p>
  <p>
    <a href="https://github.com/obliqueco/elaris/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/obliqueco/elaris/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-5e5dfb?style=flat" alt="GPL-3.0-only" /></a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux-76b4fb?style=flat" alt="macOS and Linux" />
    <img src="https://img.shields.io/badge/status-public%20beta-5e5dfb?style=flat" alt="Public beta" />
    <a href="https://github.com/obliqueco/elaris/releases"><img src="https://img.shields.io/github/downloads/obliqueco/elaris/total?style=flat" alt="Total GitHub release downloads" /></a>
  </p>
</div>

<p align="center">
  <img src="assets/elaris_demo.png" alt="Elaris browser window" width="900" />
</p>

**Elaris is in public beta.** [Download Elaris](https://github.com/obliqueco/elaris/releases) for macOS (Apple Silicon) or Linux (x86-64 and ARM64). See the [install guide](docs/install.md) for requirements and checksum verification.

**Elaris will never include built-in AI features.** [External automation](docs/README.md#ai-and-external-automation) is a separate matter.

Expect bugs and performance issues. [Report a problem](https://github.com/obliqueco/elaris/issues) with your OS, Elaris version, and steps to reproduce it. Report security problems [privately](.github/SECURITY.md).

## What Elaris does

Elaris pairs the Ladybird web engine with a Rust interface built on Elaris UI, a browser-focused framework derived from [Rune](https://github.com/anomalyco/rune). The browser is inspired by Arc, with vertical tabs, live link previews (Peek), and Split View. It also has private windows, downloads, history, and session restore. macOS and Linux are the current development targets.

**Reader View** is the book button in Site Controls, or **Show Reader View** in the page menu. It reads the loaded article locally and shows text, links and image descriptions at the original URL. A small bar at the top of the article holds back, minus and plus for text size, and the light or dark switch. The zoom shortcuts change text size while the browser menu’s page zoom controls stay disabled. Tab moves between controls and links. Space, Page Up and Page Down scroll the focused article. The back button, Escape and Back return to the same live page at its previous position. If Elaris can't find an article, the page stays in place and the command is dimmed until the page changes.

**Switching browsers?** [Bring your tabs, bookmarks and history](docs/browser-import.md) or [back up your Arc sidebar](docs/arc-migration.md). Keep your original export. Elaris does not transfer passwords or signed-in sessions.

## Quick start from source

Install Git and Python 3.9 or newer, then clone the repository:

```sh
git clone https://github.com/obliqueco/elaris.git
cd elaris
```

Preview the packages and steps first with `./elaris setup --ui --dry-run` (interface) or `./elaris setup --dry-run` (full browser). Nothing is installed during a preview.

**Work on the interface:** run `./elaris setup --ui --run`. This builds and opens the browser shell without Ladybird, so it cannot load websites. On macOS, install the Xcode Command Line Tools first. Homebrew and full Xcode are not needed for this route.

**Run the full browser:** run `./elaris setup --run`. It looks for a current local Ladybird, then a [verified prebuilt engine](SETUP.md#work-on-the-ui-with-real-web-pages), and asks before compiling Ladybird from source. On macOS, select Xcode 26 or newer and install Homebrew if building Ladybird locally. On Linux, setup may need sudo. If your distro lacks a recent Qt development kit, see [Linux in Docker](SETUP.md#linux-in-docker).

After setup, use `./elaris run --ui` for the shell or `./elaris run https://example.com` for real pages. To compile without opening a window:

| What changed? | Command |
| --- | --- |
| Interface only, no web pages needed | `./elaris build --ui` |
| Browser code, keeping the same engine | `./elaris build --fast` |
| Ladybird or the C++ bridge | `./elaris build --ladybird` |
| Both browser and engine, from source | `./elaris build` |

## Find your guide

- **Work on the code:** [Development setup](SETUP.md) for native and Docker paths, and [Contributing](CONTRIBUTING.md) for checks and PRs.
- **Understand the browser:** [Architecture](docs/architecture.md), [UI design](docs/ui-design.md), and the [documentation index](docs/README.md).
- **Package a build:** [Release procedure](docs/release.md).

## Support

If you find Elaris useful, you can support its development through [GitHub Sponsors](https://github.com/sponsors/obliqueco) or Ko-fi:

<a href='https://ko-fi.com/F8O123TMDU' target='_blank'><img height='36' style='border:0px;height:36px;' src='https://storage.ko-fi.com/cdn/kofi5.png?v=6' border='0' alt='Buy Me a Coffee at ko-fi.com' /></a>

## License

Elaris is licensed under [GPL-3.0-only](LICENSE). Contributions are welcome under the same license. See [Trademarks](docs/TRADEMARKS.md) for branding guidance.

## Star History

<a href="https://www.star-history.com/?repos=obliqueco%2Felaris&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=obliqueco/elaris&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=obliqueco/elaris&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=obliqueco/elaris&type=date&legend=top-left" />
 </picture>
</a>
