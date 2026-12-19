# Elaris UI motion, Phase 4

## Technical assessment

| Area | Existing path | Phase 4 changes |
| --- | --- | --- |
| Values and timing | `Animated` samples springs, tweens and other curves at an explicit clock time. The runtime uses scene time and display-adaptive wakes. | A completed standalone value returns its exact target with zero velocity. Inherited retargeting preserves unchanged sibling lanes. The overdamped spring evaluates its slow root without subtracting nearly equal numbers. |
| Gesture sampling | `VelocityTracker` fits recent samples and uses a fixed-size buffer. | Equal timestamps replace the last sample, stale timestamps are ignored, and callers can query at release time to discard stale momentum. |
| Sidebar and split sizing | The sidebar applies pointer travel directly within bounds and uses rubber-banding beyond them. The sidebar toggle uses a layout spring. Split resizing follows the existing browser input and layout path. | Sidebar resize shares the framework curve, restores the starting width on cancellation, and clears a pending settle on a new press. Release within bounds remains immediate. |
| Tab reorder and Favourites | Stable keys and layout transitions move surrounding tabs. The browser uses a lightweight drag visual with separate icon and label rendering. | A closed tab clears the pending visual, destination layout changes retarget the visual, and drop cleanup waits for exact deadlines instead of polling every 16 ms. |
| Shared geometry | `El::matched` transfers geometry between stable identities, while `Scene` computes position and velocity in root coordinates. | The browser's drag visual still uses its own destination measurement and estimated lifetime. Moving it onto the framework's matched-path lifecycle is follow-up work. |
| Presence and panels | Keyed transitions support enter, exit and re-entry. Downloads shares the Omnibox surface and has a static diagnostic source. | Added a Downloads re-entry regression test for both motion preferences. |
| Composition | Sequences, choreography, property tracks and layout travel already exist. | Continue using one progress value where properties have the same timing. |

## APIs and ownership

Maintain one `Animated<T>` per independently owned value. Supply monotonic seconds from
the same clock for sampling, release and retargeting. A spring starts at the current sampled
position and velocity. A tween starts at the current position and adds a decaying velocity
term to the new easing slope. A gesture can use `set` to follow input and `release` to replace
the velocity explicitly. `set` also cancels motion. Dropping a standalone value drops all
its state. The runtime owns scheduling for scene and live-property tracks.

Previously a vector retarget could extend both tween deadlines. The same API now keeps the
unchanged destination lane on its original deadline.

```rust
use elaris_ui_motion::{Animated, Curve, Vec2};

let mut position = Animated::new(Vec2::new(0.0, 0.0));
position.animate_to(Vec2::new(10.0, 20.0), Curve::linear(0.25), 0.0);
position.retarget(Vec2::new(5.0, 20.0), 0.125);
assert_eq!(position.sample(0.25).y, 20.0);
```

For a settling gesture, sample a physically displayed value, including any edge resistance.

```rust
use elaris_ui_motion::{Animated, Spring, VelocityTracker};

let mut width = Animated::new(240.0_f32);
let mut samples = VelocityTracker::new();
samples.add(1.0, 240.0);
width.set(245.0);
samples.add(1.01, 245.0);
width.release(samples.velocity_at(1.015), 240.0, Spring::SMOOTH, 1.015);
```

Use a stable `key` and an animated transaction for layout transitions.
`el().key("tab-row").animate_layout()` opts a growth-stack row's subtree into horizontal
layout changes. Layout determines the target rectangle. Drawing, clips and normal pointer
hit-testing use the runtime's presented geometry. Browser drop targeting can use stable
slot geometry to avoid feedback between moving rows and target selection.

Use `el().key("docked").matched("sidebar-surface")` and
`el().key("floating").matched("sidebar-surface")` on the two layouts of a shared element.
Keep application identity and external surfaces in browser state.

Use `el().key("panel").transition(Transition::opacity())` for keyed presence.
Add or remove it through normal view construction. Input and accessibility should follow
the live component lifecycle. If a view owns an engine surface, release it through browser
state and use a lightweight visual for any departing animation.

The scene uses its reduced-motion preference to adapt supported transitions and avoid
spatial travel where appropriate. Browser panels can also choose an opacity transition.
A caller-owned `Animated` has no environment and takes its motion policy from its caller.

## Native verification and Phase 5

The macOS release build launched with the existing pinned Ladybird build and an isolated
profile. The sidebar collapsed and expanded, and Downloads opened and dismissed. Native
accessibility snapshots verified the resulting states. The inspector recorded a mixed
exploratory session with sidebar toggles at a 60 Hz display target. Of 513 frames, CPU
frame time was 0.56 ms median and 1.03 ms p95. GPU render span was 1.86 ms median and
3.45 ms p95. GPU command-buffer execution timing was unavailable. The final retained
frame reported zero active tracks. These measurements describe one exploratory run.
A controlled comparison and full visual validation remain pending.

Run the same release interaction script against main and this branch using isolated equivalent
profiles, the same pinned Ladybird build, and the same display and appearance settings.
Capture equivalent intervals using the native inspector and compare CPU, animation update,
layout, paint, GPU render passes, redraw attribution, lifecycle activity and resource counts.
Check repeated sidebar reversals, both resize edges and Escape, tab reorder and cancellation,
Favourite reversal, tab closure and window resizing mid-flight, and rapid Downloads reopen.
Repeat in light and dark and with reduced motion enabled. Confirm redraw attribution returns
to idle after each sequence. Record actual display rates and any monitor reassociation.
Synthetic intervals in the motion tests exercise elapsed-time semantics independently of hardware.

The current runtime owns presented geometry, input, scene tracks, and wake attribution per
runtime. Hosted surfaces will need an explicit clock origin, a host-to-surface coordinate
conversion (including backing scale, origin and clips), and detach semantics that cancel
runtime wakes and release retained visuals. Shared geometry currently works within one
runtime's root space. Cross-runtime handoff needs an explicit coordinate and visual ownership
contract. Native container motion and the hosted content should consume the same target
timestamp when possible.

## Phase 4.1 integration

Sidebar resize samples the displayed width after edge resistance using each input event's
monotonic timestamp. On release, `Animated::release` seeds one scalar spring from that width
and the estimated velocity. The window's frame poll advances the spring on its own monotonic
clock and commits the sampled width directly. Shared layout uses that one width for the handle,
sidebar, and viewport. A release within the limits does not start a track. Re-grabbing cancels
the settle, and enabling reduced motion lands the legal destination on the next poll.
The browser is responsible for persisting the legal width.

The tab overlay has a stable path within each tab identity. The committed destination's
layout report provides the destination geometry and updates it on resize. Menu reversals
read the previous overlay's presented geometry before recommitting. The browser owns the
lightweight drag card and its appearance so the favicon and title can reflow with the card.
The card has no engine view and is excluded from hit-testing and accessibility.

`El::on_motion_settled_tx(revision, handler)` extends the drawn-layout observer.
It reports once the observed subtree's scene tracks and the element's composed
layout motion rest, including a resting mount or a re-armed observer with unchanged
geometry. A new revision re-arms observation in place. The browser uses this signal
to reveal the destination and remove the card. If the laid-out destination never
reports, the source's resting observer discards the pending handoff. Closing the
tab clears the handoff through the browser's model lifecycle. The existing
`El::matched` supports transfers between mounted element trees. The tab drop card
composes ordinary keyed layout, appearance and presence tracks.

### Remaining native validation

Use the same release flags, pinned Ladybird artifacts, empty profiles, window geometry,
appearance and display for both revisions. Open the local static fixture and run each
sequence in a separate inspector capture. Both native release builds replayed the same sidebar script, but frame coverage diverged
after foreground and input changes. The final light-appearance replay yielded 5 main
toggle frames and zero main resize frames, compared with 164 toggle and 105 resize
frames on Phase 4.1. The Phase 4.1 resize sample was 1.595 ms CPU median and
1.964 ms p95, with layout at 0.155 ms median and 0.196 ms p95. This is an exploratory
branch measurement. The live log did not report GPU render spans or animation-update
costs. The earlier mixed replay did not produce matching tab order, and Favourite
replay did not reach the expected tile. Use the checklist below for comparable captures.

| Scenario | Verify |
| --- | --- |
| Sidebar toggle | Reverse several times before the edge lands. At rest, check the edge, header, page viewport, and active tracks. |
| Sidebar resize | On both sidebar sides, drag within bounds, release past each limit immediately and after a pause, grab during settling, and cancel a second drag with Escape. Confirm pointer alignment, position continuity, and the final persisted width. |
| Tab reorder | Drag a background tab past adjacent rows in both directions, then cancel with Escape. Confirm the visual follows the pointer, surrounding rows settle, and the active tab stays active. |
| Favourites | Move a regular tab into Favourites and back. Repeat through the context menu mid-transition. Resize the window mid-flight, then repeat and close the moving tab. Check the favicon and title, one destination visual, and no stranded overlay. |
| Downloads | Open, dismiss, and reopen before the exit finishes. Confirm one dialog and focus restoration on final dismissal. |

Repeat in light and dark and with reduced motion enabled. Compare CPU frame, layout,
animation update, GPU render spans and redraw counts from equal sequences with the same
inspector settings. Include a separate untouched idle interval following the last settle.
Physical refresh and display reassociation still need direct measurement.

For Phase 5, keep each embedded runtime's scene and observer lifecycle scoped to its
surface. A host should sample native container geometry and the child surface against
one monotonic target timestamp and convert parent-relative geometry through the
host's backing scale and clip. Detaching a surface must discard its queued observers,
settling values and display wakes along with its retained UI.
