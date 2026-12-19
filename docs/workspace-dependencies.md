# Workspace dependencies

This graph covers all 24 Cargo workspace packages and 45 direct workspace dependencies across
supported targets. Solid arrows point from consumer to dependency. Dashed arrows indicate
optional dependencies. Development-only edges, external packages, vendored patches and the
separately built Ladybird bridge are excluded.

```mermaid
flowchart LR
    elaris --> elaris-bookmark-import
    elaris --> elaris-commands
    elaris --> elaris-core
    elaris --> elaris-memory-saver
    elaris --> elaris-session
    elaris --> elaris-ui
    elaris --> elaris-ui-kit
    elaris --> elaris-updater
    elaris-bookmark-import --> elaris-core
    elaris-commands --> elaris-core
    elaris-core --> elaris-memory-saver
    elaris-core --> elaris-migrator
    elaris-ui --> elaris-ui-core
    elaris-ui --> elaris-ui-edit
    elaris-ui --> elaris-ui-gpu
    elaris-ui --> elaris-ui-image
    elaris-ui --> elaris-ui-media
    elaris-ui --> elaris-ui-motion
    elaris-ui --> elaris-ui-spell
    elaris-ui --> elaris-ui-staging
    elaris-ui --> elaris-ui-taffy
    elaris-ui --> elaris-ui-text
    elaris-ui -.-> procwatch
    elaris-ui-core --> elaris-ui-motion
    elaris-ui-edit --> elaris-ui-core
    elaris-ui-edit --> elaris-ui-text
    elaris-ui-gpu --> elaris-ui-core
    elaris-ui-gpu --> elaris-ui-motion
    elaris-ui-gpu --> elaris-ui-staging
    elaris-ui-image --> elaris-ui-core
    elaris-ui-kit --> elaris-ui
    elaris-ui-kit -.-> elaris-ui-highlights
    elaris-ui-kit -.-> elaris-ui-mermaid
    elaris-ui-kit --> elaris-ui-motion
    elaris-ui-media --> elaris-ui-core
    elaris-ui-media --> elaris-ui-gpu
    elaris-ui-media --> elaris-ui-image
    elaris-ui-media --> elaris-ui-staging
    elaris-ui-mermaid --> elaris-ui
    elaris-ui-spell --> elaris-ui-core
    elaris-ui-text --> elaris-ui-core
    elaris-ui-text --> elaris-ui-image
    elaris-ui-text --> elaris-ui-motion
    elaris-ui-theme-opencode --> elaris-ui
    elaris-ui-theme-opencode --> elaris-ui-kit
```

To audit the graph, run `cargo metadata --locked --no-deps --format-version 1` at the repository
root. For each package, keep dependencies whose names appear in the workspace and whose
`kind` differs from `dev`. Use `optional` to choose the arrow. To inspect a specific resolved
build, use `cargo tree --locked -p elaris -e normal,build` with its feature flags.

See [architecture](architecture.md) for state owners and runtime interactions.
