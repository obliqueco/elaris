# Elaris documentation

## AI and external automation

Elaris will never include AI features. That rules out built-in assistants, page summaries and other AI features, whether optional or enabled by default, running locally or hosted remotely.

A future command-line interface could let external tools, including AI agents, control Elaris. The external tool would run the AI. The browser would only execute commands.

## Guides

| I want to… | Start here |
| --- | --- |
| Try the public beta | [Download Elaris](https://github.com/obliqueco/elaris/releases) · [Installation instructions](install.md) |
| Switch from another browser | [Import tabs, bookmarks and history](browser-import.md) |
| Choose a profile and container for a Space | [Spaces and containers](browsing-contexts.md) |
| Change settings or shortcuts | [Configuration](configuration.md) |
| Add filters or check supported rule syntax | [Content blocking](content-blocking.md) |
| Build or run from source | [Development setup](../SETUP.md) |
| Contribute a change | [Contributing](../CONTRIBUTING.md) |
| Report a security problem | [Security policy](../.github/SECURITY.md) |
| Review project policies | [Code of conduct](../.github/CODE_OF_CONDUCT.md), [trademarks](TRADEMARKS.md) |
| Build or test the native engine | [Ladybird bridge](../bridge/README.md) |
| Package or publish a release | [Release procedure](release.md), [macOS signing](macos-signing.md), [update publication setup](update-publication.md) |
| Review beta testing and outstanding risks | [Public beta readiness](public-beta-readiness.md) |

## How Elaris works

- [Architecture](architecture.md): code map, browser threads, and local storage.
- [Repository layout](repository-layout.md): where source, tooling, benchmarks, assets, and documentation belong.
- [UI design and checks](ui-design.md): layout, controls, and graphical verification.
- [Accessibility](accessibility.md): how the chrome and pages reach assistive technology, what is verified, what is not, and how to build accessible UI.
- [Private browsing](private-browsing.md) and [downloads](downloads.md): behavior, boundaries, and tests.
- [Passkeys](passkeys.md): what works today, Apple's entitlement requirement, and open work.
- [Multiple windows](multi-window.md) and [live tab transfers](live-tab-transfer.md): ownership, restoration, and platform limits.
- [Elaris UI](ElarisUI.md): the in-repo UI framework, its Rune provenance and upstream patch adoption.
- [WebExtensions](adr/0003-webextensions-on-ladybird.md): adopting Ladybird's native WebExtensions implementation.
- [Architecture decisions](adr/): why major structural choices were made.
- [Benchmarks](../benchmarks/README.md), [webview performance](performance/webview.md), and [memory audit](performance/memory-audit.md): methods, results, and limits.

## Historical notes

- [Ladybird embedding research](ladybird-embedding.md): initial design and investigation, not the current build guide.
- [Quality audit](quality-audit.md): earlier findings and verification results.
- [0.2.0](release-notes/0.2.0.md), [0.1.1](release-notes/0.1.1.md), [0.1.0-alpha.7](release-notes/0.1.0-alpha.7.md), [0.1.0-alpha.2](release-notes/0.1.0-alpha.2.md), [0.1.0-alpha.1](release-notes/0.1.0-alpha.1.md): release-specific notes. See [Install Elaris](install.md) for current package instructions.
