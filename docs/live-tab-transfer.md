# Live tab ownership transfer

The engine thread owns Ladybird views in a map keyed by global tab ID. The native bridge delivers callbacks using that identity, and each Browser drains only the updates for its current tabs. A tab carries the shared Elaris UI pixel stream that the engine writes into. Elaris UI draws that stream in the owning window's viewport. Moving a tab between Browser instances on the same engine therefore preserves the view, compositor, and queued updates. The destination's normal viewport synchronization applies its dimensions, scale, visibility, and focus to the existing view.

The browser transfer validates both owners and the destination section index before removing the tab. It retains the tab ID and surface, releases source page focus, and activates the moved tab in the destination. Source replacement selection uses the same logic as closing a tab. A failed validation leaves both browsers unchanged.

## Original UI integration constraints

Rune revision `9553c9a` (before Elaris UI became in-repo source) exposes drag positions in the originating window and provides window placement in physical pixels on macOS and X11. Its placement API explicitly returns no coordinates on Wayland. Placement alone also cannot identify the topmost eligible window when windows overlap. A complete gesture needs platform-aware hit testing and a preview that can follow the pointer outside the source surface. Wayland needs compositor-mediated drag handling or a reduced feature set.

## Existing-window coordination

A source window can request a handoff through `AppState::request_tab_transfer`.
The destination validates the index and engine and reserves space during its own
Elaris UI poll. The source then moves the live tab into the coordinator, and the
destination revalidates before claiming it. Escape or window closure cancels a
pending handoff. If extraction already happened, the source restores the tab
before its next normal session save or window teardown.

Once extracted, both participants suspend their routine session saves. For
ordinary windows, the registry retains the previous complete layout until the
destination claims the tab. At commit, the coordinator replaces both window
records and sends a single snapshot to the existing atomic session writer.
Transfers within private windows stay in memory. Mini windows are never saved, so
a transfer from or to one writes only the ordinary window's record. The source acknowledges that
snapshot in its next poll before routine saving resumes, and then saves anything
that changed in the source after the snapshot. A crash before the
snapshot is written can restore the previous layout.

Until the tab lands, Elaris blocks container erasure. Neither window can delete a
Space or change its container because the tab may need to return to it. An extension cannot
close either window, and a mini window whose only tab is moving stays open.

A move an extension asked for is refused if the destination stopped using the default
profile before its turn, since extensions address only windows that use it.

The coordinator currently processes one handoff at a time. A final-tab
transfer removes the source record in the same atomic snapshot as the
destination update. The source closes through Elaris UI after the storage worker
acknowledges the write. A write failure returns the live tab to the source.

## Dragging between existing windows

After the normal tab drag threshold, the source tracks the window under the
pointer. The destination uses its own sidebar or horizontal strip geometry
to choose a section and slot. On Linux, a drop on the page of an eligible
window appends to the regular list. Tab slots take precedence and a refused
move keeps the source intact. The destination previews the slot in its list,
strip or Favourites grid. Holding the tab at the edge scrolls the destination
list, as a drag within one window does.
Release resolves the target again before the coordinator validates and commits
it. Escape, pointer cancellation, and window closure clear the preview. The
blank tab list below New Tab accepts a drop into an empty window. A stalled
handoff or lost macOS mouse-up clears the preview and unwinds the drag.

On macOS, AppKit supplies the window under the pointer and converts from screen
points to the target content view. On X11, Elaris UI's desktop pixel coordinates
are converted using the destination's content origin and scale. The X11 path
rejects ambiguous hits in overlapping Elaris windows and checks at release that the
destination is not covered by another application.

Wayland uses surface-local coordinates. With multiple windows on Hyprland,
the compositor takes the grab at the drag threshold and carries an image of
the card across surfaces as soon as its capture arrives. The display reader
accepts this seat's per-gesture marker without waiting for a frame. It carries
no tab data. Only a drop on a validated local target can commit a move.
The receiving window computes its own insertion slot and scrolls at the
edges. On compositors such as Sway, Elaris keeps the ordinary pointer grab
and uses the surface entered after button release to resolve a move. There
is no live destination preview on that path.

A card can carry a single tab or its joined split. A multi-selection stays
in the source window. During a live preview, the destination shows the
original title and favicon under the grab point. The source list closes
the gap while the destination holds its insertion slot through commit. The
preview settles into the row or Favourites tile using the existing Elaris UI
spring and reduced-motion behavior. A collapsed sidebar with no visible row
skips this animation. A press on the arriving slot follows the tab or split
through commit, including when the first pinned row replaces a temporary pin
target. The row accepts the next drag while the card is still moving. Its
controls take input once visible. A cancelled handoff restores the source
layout and return animation.

On macOS, a process-wide Elaris UI overlay carries the floating tab outside the
source window, including over desktop space. It passes pointer events through,
requests no keyboard focus, and is skipped by native window hit testing.
Placement uses AppKit points and retains the original grab offset across
displays. The existing inline preview is available if the overlay fails.

## Detaching onto the desktop

On macOS, releasing a single tab over a usable desktop area at least 28 points
outside the source frame queues one new browser window. A drop over another
Elaris window uses the transfer path for existing windows. AppKit desktop and
Finder windows do not consume the detach gesture. AppKit positions the new
frame near the pointer and clamps it to the visible bounds of the pointer's
display. The source keeps the tab until the new window is ready and the ordinary
live transfer can commit. The tab keeps its original section.

A pending window is excluded from session saves. Escape, close, native creation
failure, or a readiness timeout cancels the handoff and discards the tentative
window. A successful transfer between ordinary windows saves the destination
and updates or removes the source record in one snapshot.

Linux requires a release more than 28 logical points outside the source
window to detach. On X11, the browser checks the window manager's frame
under the pointer and uses the RandR monitor and EWMH work area for
placement when available.

With a Wayland pointer grab, a release outside Elaris detaches. If focus
stays on the source, this is safe only with one ready browser window.
Hyprland retains focus even over another window. With multiple windows,
Elaris requires a data-device drop with actual motion beyond the margin.
The drop can arrive on the source itself over an empty desktop. To receive a
drop over wallpaper, Elaris creates a transparent background target on each
output during the grab. It takes no keyboard focus and sits below ordinary
windows and desktop widgets on higher layers. It needs layer shell, the
viewporter and single-pixel buffers.

The background target measures outward travel from its first motion on the
drop output, along the edge the source saw the pointer cross. Crossing
another window preserves that edge. Detachment requires more than 28
logical points on that axis. A quick release without enough
samples, Escape or a rejected offer leaves the tab in place. Cancellation
alone never creates a window. Touch gestures stay local. The compositor
places new windows.

The floating-to-inline handoff keeps the preview's appearance until the landing
animation starts, then transitions to the active tab style and drops the
floating shadow. Native window ordering and mixed-scale behavior still need
graphical verification.
