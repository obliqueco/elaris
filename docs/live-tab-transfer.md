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

Until the tab lands, no profile can be deleted, and a participant cannot delete a
Space or change its profile, since the tab may have to return to it. An extension cannot
close either window, and a mini window whose only tab is moving stays open.

A move an extension asked for is refused if the destination stopped using the default
profile before its turn, since extensions address only windows that use it.

The coordinator currently processes one handoff at a time. A final-tab
transfer removes the source record in the same atomic snapshot as the
destination update. The source closes through Elaris UI after the storage worker
acknowledges the write. A write failure returns the live tab to the source.

## Dragging between existing windows

After the normal tab drag threshold, the source tracks the window under the
pointer. The destination converts the pointer to its sidebar coordinates and
uses the existing section and insertion geometry. Its preview takes a slot in
the normal animated list or adaptive Favourites grid. Holding the tab at an
edge of the destination's list scrolls it, as a drag within one window does.
Release resolves the target again before the coordinator validates and commits
it. Escape, pointer cancellation, and window closure clear the preview. The
blank tab list below New Tab accepts a drop into an empty window. A stalled
handoff or lost macOS mouse-up clears the preview and unwinds the drag.

On macOS, AppKit supplies the window under the pointer and converts from screen
points to the target content view. On X11, Elaris UI's desktop pixel coordinates
are converted using the destination's content origin and scale. The X11 path
rejects ambiguous hits in overlapping Elaris windows and currently cannot
detect occlusion by other applications. Wayland provides no desktop coordinates
through Elaris UI and retains in-window dragging.

Cross-window gestures here move a single tab. Split groups retain their
local drag behavior. While the pointer is over another Elaris window, the
destination shows the original title and favicon under the grab point. The
source list closes the gap while the destination holds its insertion slot
through commit. The preview then settles into the laid-out row or Favourites
tile using the existing Elaris UI spring and reduced-motion behavior. A cancelled
handoff restores the source layout and return animation.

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

X11 desktop detachment accepts exposed root space and desktop windows that
advertise their EWMH desktop type on the hit window. Placement uses the RandR
monitor under the pointer and intersects it with the current desktop's EWMH
work area when available. Window managers that wrap the desktop in an untyped
frame can cause the gesture to be rejected. X11 runtime remains unverified.

The Elaris UI backend supplies no global Wayland window positions, and Elaris UI's
drag-out source path is disabled there. Supporting window-to-window transfer
requires a compositor-mediated drag with a seat serial, an application-owned
tab identity payload, and destination-local drop coordinates. A rejected desktop
drop provides no global position for placing a new toplevel. Wayland retains
local tab dragging while those framework capabilities are unavailable.

The floating-to-inline handoff keeps the preview's appearance until the landing
animation starts, then transitions to the active tab style and drops the
floating shadow. Native window ordering and mixed-scale behavior still need
graphical verification.
