# A simpler Elaris UI API

**Status:** design plan; no API changes are made by this document.

This plan describes how the everyday Elaris UI API should feel. Code below is an API sketch, not
currently compilable code. Names can change during a prototype; the goals and behavior should not.

## The goal

Make common UI easy to import, read, theme, compose, and make interactive. A developer should be
able to build a normal screen from a small set of components without manually wiring colors,
corner radii, accessibility roles, labels, focus behavior, and click handling on every element.

Keep the existing low-level element API available for unusual layouts and custom rendering. The
simple path should be the default; the advanced path should remain possible without a second
framework.

## What exists today

Elaris UI already has strong building blocks:

- `elaris-ui` provides `El`, `row()`, `col()`, `text()`, layout, input, accessibility, and typed
  state callbacks such as `.on_press(...)` and `.on_press_tx(...)`.
- `elaris-ui-kit` provides reusable controls and containers. A typical control currently needs a
  builder and an explicit theme, such as `Button::new("Save").build(&kit)`.
- Theme-related definitions are spread across `elaris-ui-core::tok`,
  `elaris-ui-core::theme`, `elaris-ui-kit`'s `Kit`, the theme example crate, and the browser's
  `src/ui/theme.rs`.
- Accessibility roles and labels are available, and many kit components already set them. Some
  lower-level views still need to supply them by hand.

The redesign should simplify how these pieces are reached and composed. It should not discard the
rendering, layout, input, accessibility, or state work already in place.

## The everyday view

The normal case should need one import and no per-component theme argument or `.build(&kit)` call.
The view receives its usual app state and `Cx`; it gets a small UI context once, and components
resolve their appearance from it.

```rust
use elaris_ui_kit::prelude::*;

fn settings_view(state: &Settings, cx: &mut Cx<Settings>) -> El {
    let ui = cx.ui();

    col()
        .gap(space::S2)
        .child(heading("Appearance"))
        .child(
            ui.button("Save")
                .primary()
                .on_click(|state: &mut Settings| state.save()),
        )
}
```

The example is illustrative. The important parts are the shape of the usage:

- One curated prelude imports the common layout functions, components, state/context types, and
  spacing tokens.
- Theme and system appearance are selected at the view or app boundary, then flow to components.
- A configured component can be passed straight to `.child(...)` or `.children(...)`.
- A standard control does not require a separate theme lookup, theme argument, root wrapper, or
  manual accessibility role.

The prelude should be small and intentional. Users who prefer explicit imports can still import
individual names. The lower-level `elaris-ui` crate remains available for framework internals and
specialized views.

## Components are ordinary composable Rust

An app component should usually be a plain function returning `El`. It can be placed anywhere an
element can be placed:

```rust
fn setting_row(label: &str, control: El) -> El {
    row()
        .gap(space::S2)
        .center_y()
        .child(text(label))
        .child(control)
}

fn settings_content(ui: &Ui, state: &Settings) -> El {
    col().child(setting_row(
        "Appearance",
        ui.switch(state.dark_mode).label("Dark mode"),
    ))
}
```

Composition rules:

- A component returns an `El`, so it nests through `.child(...)` and `.children(...)` like any
  other element.
- Use a few named function parameters for a small component. Introduce a plain props struct when
  it has several options or multiple content slots.
- Use ordinary Rust functions and closures first. A macro or component trait is not required to
  make a component reusable.
- Components that need theme tokens can take the lightweight `Ui` context. Components that only
  compose semantic controls need no manual palette or metrics plumbing.
- Give repeated components stable, scoped keys. A component's internal keys should not collide
  with keys in the surrounding view.
- A component may offer named content slots where useful, such as a leading icon, body, and
  trailing action. Do not make every one-child component introduce a slot framework.

`Ui` is a proposed context handle, not a requirement to pass a `Kit` into every widget. A view
should acquire it once from `Cx`; it supplies the current theme and other view-scoped defaults to
the high-level components. Its exact representation should be decided by a small prototype.

## One readable theme source

The framework should have one typed semantic theme contract, defined and documented in
`crates/elaris-ui-kit/src/theme.rs`. The module should say what a token is for, rather than only
exposing palette indices or unnamed numbers. The kit is the right owner because it owns the
components that consume those semantics; the lower-level `elaris-ui` crate must not depend on the
kit.

The theme contract should cover:

- **Surfaces:** window/page, raised panel, floating surface, and overlay.
- **Content:** primary and secondary text, icons, placeholder, and inverse content.
- **States:** accent, danger, success, warning, focus, selection, hover, pressed, and disabled.
- **Shape and layout:** spacing, control metrics, radii, and borders.
- **Type and depth:** typography roles, elevation/shadow, and component motion defaults.

Reusable components read semantic values from the theme. They do not contain app-specific hex
colors, independently invent a dark palette, or repeat default radius and padding values at each
call site. App-specific branding belongs in the app's theme definition; it fills or overrides the
framework's semantic theme rather than replacing component implementations.

Theme behavior:

- System appearance is the default. A caller can explicitly choose light or dark appearance, and
  a window's resolved appearance is available to its components without each view checking a
  `dark: bool`.
- Theme changes invalidate the affected view and use the framework's existing color motion and
  reduced-motion behavior.
- Theme tokens remain typed Rust values. Loading or overriding a theme from data can be supported,
  but ordinary app code should not need string token lookups or JSON to use the defaults.
- Custom components can read semantic tokens through `Ui` when they need to draw their own
  surface. Common components should choose their own semantic tokens internally.
- Keep the browser's product choices in `src/ui/theme.rs`; keep generic theme structure and
  defaults in the framework. The browser should not become a dependency of the framework.

Before implementing this, reconcile the overlapping responsibilities of `tok`,
`elaris-ui-core::theme`, `elaris-ui-kit::Kit`, and the app theme. The end state should have one
clear semantic token pipeline, not another theme type layered beside the current ones.
`elaris-ui-core::theme` can keep low-level color loading and blend-mode helpers, but should not
remain a second component-facing semantic theme API.

## Clicks, actions, and state

The common action should be short and typed:

```rust
ui.button("New tab")
    .primary()
    .on_click(|state: &mut BrowserState| state.new_tab());
```

The high-level `.on_click(...)` should mean **activate this control**. Pointer activation, the
control's normal keyboard activation, and an assistive-technology activation should reach the same
handler once. A separate transaction-aware form should be available for actions that also need
framework operations:

```rust
ui.button("Open settings")
    .on_click_tx(|state: &mut BrowserState, tx: &mut Tx| {
        state.open_settings(tx);
    });
```

The exact method names can follow the prototype, but the distinction should stay clear:

- A state-only handler mutates the app's typed state; the view is rebuilt from that state.
- A transaction-aware handler can also request framework work through `Tx`.
- Controls such as text fields and switches expose a simple typed change callback or binding.
- Disabled controls do not activate their handlers and expose their disabled state visually and
  semantically.
- Existing `.on_press(...)` and `.on_press_tx(...)` remain available as low-level APIs during
  migration. The new component API should reuse their event and transaction machinery rather than
  create a parallel action system.
- Longer workflows, asynchronous work, and browser policy remain in app state and app services.
  Components expose events; they do not own navigation, persistence, or browser decisions.

The low-level `El` API should not guess that every clickable container is a button. A high-level
`button(...)` has button semantics by construction. A custom interactive container can explicitly
choose its role and keyboard behavior.

## Semantics should come with the component

Standard components know their accessibility role, states, and keyboard behavior:

- `button("Save")` is a button and uses “Save” as its accessible name.
- `switch(value).label("Dark mode")` exposes a labelled switch and its checked state.
- A text input's visible field label is connected to the input; help and validation text are
  associated with it.
- An icon-only button requires an explicit accessible label. An icon's visual name is not a
  reliable substitute.
- Focus, disabled, checked, selected, expanded, and invalid states stay in sync between rendering,
  input handling, and the accessibility tree.

The component API should make the accessible path the normal path. Raw elements remain available
and explicit for custom widgets. It should not hide a missing label or invent an incorrect role.

## Component surface

Start with a small set that covers normal screens and demonstrates the API end to end:

| Area | First components | Expected defaults |
| --- | --- | --- |
| Layout | row, column, spacer, divider | shared spacing and predictable flex behavior |
| Content | text, heading, label, icon | theme typography and semantic text role |
| Surfaces | card, panel, section | semantic surface, radius, border, and padding |
| Actions | button, icon button, link | role, focus, hover/press/disabled states, typed activation |
| Forms | text input, text area, switch, checkbox | labels, values, state, and typed change handlers |
| Overlays | menu, popover, dialog, select | trigger semantics, focus/dismiss behavior, themed surface |

The framework already has many controls in `elaris-ui-kit`. The first implementation should
identify which current controls fit this surface and simplify their construction. It should not
create a duplicate component catalogue.

Overlays should compose as components too. A normal view should not have to allocate and thread a
separate `Vec<El>` for every menu, select, or popover. The common root/context should manage their
overlay mounting and lifetime. Keep explicit overlay layers available for advanced cases that
need custom ordering or hosting.

## Import and package boundary

Use `elaris-ui-kit` as the ergonomic application-facing facade. It already depends on `elaris-ui`,
so it can re-export the small set of base types and layout helpers needed by normal app views. The
ordinary case should need one import:

```rust
use elaris_ui_kit::prelude::*;
```

Keep the lower-level `elaris-ui` crate focused on elements, rendering, runtime, input, and platform
integration. Do not make it depend on the kit and introduce a dependency cycle. The kit facade can
re-export `El`, `Cx`, `Tx`, common layout/text helpers, and the standard component API.

## Migration plan

1. **Prototype the shape.** Implement one view with a button, icon button, card, text input, and
   one overlay. Exercise the theme context, child composition, callbacks, keyboard activation,
   and accessible names before expanding the API.
2. **Unify theme access.** Establish the typed semantic theme and view context. Map the current
   built-in tokens, `Kit`, theme loading, and browser theme into that path. Avoid migrating all
   screens while the token shape is still changing.
3. **Add the facade and core components.** Provide the curated prelude, components that resolve
   their theme automatically, composable configured values, and standard action/change methods.
   Preserve direct access to the old builders.
4. **Document component authoring.** Add short examples for a view, a reusable function
   component, a props struct, a state-only action, a transaction-aware action, and a custom
   themed component.
5. **Migrate by screen.** Move the browser toolbar, sidebar, settings, and simpler panels first.
   Keep each migration focused and compare light/dark appearance, keyboard behavior, accessibility,
   and interaction states as each screen moves.
6. **Remove duplication after migration.** Once callers use the facade, delete redundant wrappers
   or token paths only after confirming they have no remaining users. Keep advanced primitive APIs.

There is no big-bang rewrite. Existing views continue to build while new components are introduced,
and each migrated screen should be reviewable on its own.

## Acceptance criteria

The design is successful when:

- A typical app view uses one curated import and does not pass a theme into every component.
- A developer can write a custom component as a plain function returning `El`, then nest it with
  `.child(...)` or `.children(...)`.
- Standard components can be composed without a per-widget `.build(&kit)` step or a separate
  overlay vector in ordinary views.
- A button needs one typed handler; pointer, keyboard, and assistive activation call it once.
- Visible text provides sensible accessible names, while icon-only controls require an explicit
  label.
- Light, dark, and system appearance use the same component code; app overrides change semantic
  tokens in one theme definition.
- Disabled, focus, pressed, checked, selected, and expanded states agree across pixels, input, and
  the accessibility tree.
- The old low-level API can still express specialized controls and layouts.
- The simpler facade adds no avoidable render layers, per-frame theme work, hidden global state,
  or new runtime dependency.
- macOS and Linux remain first-class and shared components do not acquire platform-specific
  behavior.

## Decisions to settle in the prototype

These are implementation details, not reasons to delay the direction:

- Whether `Cx::ui()` returns a small borrowed context or binds theme defaults through another
  scoped mechanism. It must remain per-window and must not use process-global mutable theme state.
- How configured component builders compose into `El` without a visible `.build(theme)` call.
  Prototype the lightest Rust-shaped solution before adding a trait or macro.
- How overlay components register with the view root while preserving deterministic ordering and
  lifetime.
- Which names best fit the existing vocabulary (`on_click` versus `on_activate`, and `col()` versus
  `column()`). Keep one obvious everyday name and retain old names as migration aliases where
  useful.
- Which existing `Kit` fields and legacy token aliases can be collapsed after real call sites
  migrate.

## Out of scope

- Replacing the renderer, retained element tree, layout engine, or typed app state model.
- Moving browser business logic into Elaris UI or the component kit.
- Requiring a JSX-like language, a procedural macro, or a new component trait for ordinary views.
- Removing low-level APIs before the browser has migrated and the replacement is proven.
- Adding dependencies or a CSS-like runtime solely to shorten Rust call sites.
