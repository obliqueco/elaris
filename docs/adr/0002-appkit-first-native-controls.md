# AppKit first for native Apple controls

Elaris UI is Elaris's primary Rust UI framework. AppKit is its primary native Apple integration for controls, materials, popovers, and interaction effects. Production native controls use public AppKit APIs, including AppKit's Liquid Glass button and glass container APIs where available.

SwiftUI hosting remains available as an optional experimental Elaris UI feature, disabled by default and absent from production browser builds. It should be considered for production only when it demonstrates a specific benefit that AppKit cannot reasonably provide.

Run the experimental comparison on macOS with:

```sh
cargo run -p elaris-ui --features native-swiftui --example native_swiftui
```
