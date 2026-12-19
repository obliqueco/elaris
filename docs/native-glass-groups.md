# Native glass groups

`Cx::native_glass_group` lays out keyed descendants under one native glass proximity container.
On macOS 26 and later, Elaris hosts that subtree with public AppKit
`NSGlassEffectContainerView` and sets its `spacing` property from `GlassGroup::spacing`. Descendant
`Cx::native_glass` surfaces remain independently keyed embedded surfaces; their existing Metal
layers and `NSGlassEffectView`s are retained when the group is updated or membership changes.
AppKit decides whether compatible glass views merge. Elaris only updates their committed and
animated geometry. Descendant native controls share the group hierarchy for stacking and input
routing, but their glass bezels do not merge through this container API.

```rust,ignore
let back = cx.native_glass("back-surface", 18, back_content);
let forward = cx.native_glass("forward-surface", 18, forward_content);
let group = cx.native_glass_group(
    "navigation-glass",
    GlassGroup::new().spacing(12.0).children([back, forward]),
);
```

Glass groups are keyed and scoped to one window host. Reusing a key updates spacing and membership;
removing the group releases its AppKit container. Glass-style `NSButton`s are not
`NSGlassEffectView`s, so AppKit does not merge those buttons through this API. They remain native
controls, retain their native interaction and accessibility behavior, and dispatch through the
same Rust state as controls outside a group.

## Platform behavior and limits

- macOS 26 and later: `NSGlassEffectContainerView` is discovered at runtime. When available,
  compatible descendant `NSGlassEffectView`s use AppKit's proximity merging and batching.
- Older macOS: glass surfaces keep the existing independent material fallback; no container class
  is instantiated.
- Linux and Windows: the group is a layout wrapper. The platform keeps its existing material and
  native-control fallbacks; it does not imitate Apple's glass effect.
- The group container participates only in descendant glass composition. Arbitrary GPU surfaces,
  native controls, and nested groups are not merged by
  AppKit. Keep native glass surfaces unnested and avoid placing GPU siblings above their rectangles.
- AppKit's SDK does not expose a separate glass morph API. Proximity merging is AppKit-owned; Elaris
  does not draw connecting shapes or emulate material transitions.

The showcase is `cargo run -p elaris-ui --example native_glass_groups`. Build a release binary with
`cargo build --locked --release -p elaris-ui --example native_glass_groups`.
