// SPDX-License-Identifier: GPL-3.0-only

//! Owns the temporary page and transfers its existing view into the tab strip on promotion.

use super::split::Split;
use super::{Browser, Command, Tab, TabId, ViewCommand};
use elaris::engine_api::LinkClick;
use elaris_core::context::ProfileId;
use elaris_core::settings::PeekClick;

pub(crate) const OUTSET: f32 = 4.0;
pub(crate) const ACTION_SIZE: f32 = 32.0;
pub(crate) const ACTION_GAP: f32 = 8.0;

pub(crate) struct PeekState {
    pub(crate) page: Box<Tab>,
    pub(crate) extension: Option<ExtensionPopup>,
    /// The tab whose link opened this preview, kept when a link inside Peek replaces it.
    pub(crate) source: TabId,
    /// Click position relative to the entire content region, in logical points.
    pub(crate) origin: [f32; 2],
}

/// Ladybird keeps a popup within these CSS-pixel bounds, so the card and the engine's viewport
/// are held to the same ones.
const EXTENSION_POPUP_MIN: [f32; 2] = [25.0, 25.0];
const EXTENSION_POPUP_MAX: [f32; 2] = [800.0, 600.0];
/// What the card and its frame leave of the content region, and where the site-controls button
/// sits above it.
const EXTENSION_POPUP_MARGIN: [f32; 2] = [48.0, 96.0];

/// An extension uses the temporary page's surface and input routing, but owns its size.
pub(crate) struct ExtensionPopup {
    pub(crate) name: String,
    pub(crate) preferred: [f32; 2],
    pub(crate) bounds: Option<[f32; 4]>,
    pub(crate) ready: bool,
}

impl ExtensionPopup {
    /// The page's size, as the card shows it and the engine lays it out: what the page asked for,
    /// within Ladybird's limits and the room in the content region (the page scrolls past that).
    /// Both read this, so the viewport never waits on a layout pass to catch up with the card.
    pub(crate) fn size(&self, room: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|axis| {
            let most = EXTENSION_POPUP_MAX[axis]
                .min(room[axis] - EXTENSION_POPUP_MARGIN[axis])
                .max(EXTENSION_POPUP_MIN[axis]);
            self.preferred[axis].clamp(EXTENSION_POPUP_MIN[axis], most)
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Tab,
    Split,
}

pub(crate) struct Geometry {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Geometry {
    pub(crate) fn page_size(&self) -> [f32; 2] {
        [self.width, self.height]
    }
}

pub(crate) fn geometry([width, height]: [f32; 2]) -> Geometry {
    // Reserve matching margins so the detached controls fit without shifting the card.
    let panel_width = (width * 0.86).min((width - 2.0 * (ACTION_SIZE + ACTION_GAP)).max(0.0));
    Geometry {
        x: (width - panel_width) / 2.0,
        y: -OUTSET,
        width: panel_width,
        height: height + 2.0 * OUTSET,
    }
}

/// Who opens a link clicked with `mods` held, when `click` is the one that previews links. A
/// Shift-click that does not preview opens a window, as in other browsers.
pub(crate) fn link_click(click: PeekClick, mods: elaris_ui::Mods) -> LinkClick {
    if mods.cmd || mods.ctrl || mods.logo || mods.shift == mods.alt {
        return LinkClick::Engine;
    }
    match click {
        PeekClick::Shift if mods.shift => LinkClick::Peek,
        PeekClick::Alt if mods.alt => LinkClick::Peek,
        _ if mods.shift => LinkClick::Window,
        _ => LinkClick::Engine,
    }
}

/// Whether `url` is of a kind that a link may open away from its page.
fn opens_outside_page(url: &str) -> bool {
    matches!(
        url.split_once(':').map(|(scheme, _)| scheme),
        Some("http" | "https" | "file")
    )
}

impl Browser {
    pub(crate) fn page(&self, id: TabId) -> Option<&Tab> {
        self.peek
            .as_ref()
            .map(|peek| peek.page.as_ref())
            .filter(|page| page.id() == id)
            .or_else(|| {
                self.extension_sidebar
                    .as_ref()
                    .filter(|p| p.page.id() == id)
                    .map(|p| p.page.as_ref())
            })
            .or_else(|| self.tab(id))
    }

    pub(crate) fn input_page(&self) -> Option<TabId> {
        self.peek
            .as_ref()
            .map(|peek| peek.page.id())
            .or_else(|| {
                self.shown_sidebar()
                    .filter(|p| p.focused)
                    .map(|p| p.page.id())
            })
            .or(self.selection.active())
            .filter(|&id| {
                self.page(id).is_some_and(|tab| {
                    tab.authentication.is_none() && !tab.page_covered && !tab.reading()
                })
            })
    }

    pub(super) fn open_peek(&mut self, source: TabId, url: String, request: u64) -> bool {
        self.start_peek(source, url, Some(request))
    }

    pub(crate) fn peek_address(&mut self, url: &str) -> bool {
        let Some(source) = self.active_tab().map(Tab::id) else {
            return false;
        };
        self.start_peek(source, url.to_owned(), None)
    }

    /// Opens the link the page menu `request` was opened on in Peek.
    pub(crate) fn peek_context_link(&mut self, source: TabId, point: [f32; 2], request: u64) {
        self.note_peek_origin(source, point);
        self.send(source, ViewCommand::PeekContext(request));
    }

    /// Whether the page `source` is on screen, in Peek or a pane, and `url` is one Peek opens.
    pub(super) fn can_peek(&self, source: TabId, url: &str) -> bool {
        let is_preview = self
            .peek
            .as_ref()
            .is_some_and(|peek| peek.page.id() == source);
        (is_preview || self.visible_tabs().contains(&Some(source))) && opens_outside_page(url)
    }

    /// The click that previews links in `source`. Peek covers a tab, so none does in the extension
    /// sidebar.
    pub(super) fn peek_click_in(&self, source: TabId) -> PeekClick {
        if self
            .extension_sidebar
            .as_ref()
            .is_some_and(|panel| panel.page.id() == source)
        {
            PeekClick::Off
        } else {
            self.peek_click
        }
    }

    /// Whether a link clicked in `source` may open in a new window. Unlike Peek, which covers a tab,
    /// a window can also come from the extension sidebar.
    pub(super) fn can_open_window(&self, source: TabId, url: &str) -> bool {
        let in_sidebar = self
            .shown_sidebar()
            .is_some_and(|panel| panel.page.id() == source);
        self.can_peek(source, url) || in_sidebar && opens_outside_page(url)
    }

    fn start_peek(&mut self, source: TabId, url: String, request: Option<u64>) -> bool {
        // Peek browses with the profile of the page it came from.
        let owner = self
            .page(source)
            .and_then(|tab| Some((tab.site(), tab.handle(&self.engines)?.into_owned())));
        if !self.can_peek(source, &url) || owner.is_none() {
            if let Some(request) = request {
                self.discard_prepared(source, request);
            }
            return false;
        }
        let Some((site, engine)) = owner else {
            return false;
        };
        self.reset_input();
        let previous = self.peek.take();
        let opener = previous
            .as_ref()
            .filter(|old| old.page.id() == source)
            .map_or(source, |old| old.source);
        let [width, height] = self.window.viewport;
        let origin = self
            .peek_origin
            .take()
            .filter(|(owner, _)| *owner == source)
            .map_or([width / 2.0, height / 2.0], |(_, point)| point);
        let id = TabId::next_in(self.window.id);
        let mut page = Box::new(Tab::new(id, url));
        page.set_site(site);
        page.set_space(self.active_space);
        if request.is_some() {
            page.engine.pending_load = None;
        }
        page.loading = true;
        if let Some(old) = &previous
            && old.page.engine.focused
            && let Some(old_engine) = old.page.handle(&self.engines)
        {
            old_engine.send(Command::View(old.page.id(), ViewCommand::Focus(false)));
        }
        engine.open(id, page.surface.clone(), self.private, self.display);
        page.engine.opened = true;
        let zoom = self.zoom_of(page.profile()).default;
        if zoom != 100 {
            engine.send(Command::View(id, ViewCommand::SetZoom(zoom)));
        }
        self.peek = Some(PeekState {
            page,
            extension: None,
            source: opener,
            origin,
        });
        self.sync_engine();
        // A replacement originating inside Peek still needs the previous view's descriptor.
        if let Some(request) = request {
            self.send(id, ViewCommand::LoadPrepared { source, request });
        }
        if let Some(old) = previous {
            self.destroy_peek(old);
        }
        true
    }

    pub(crate) fn extension_popup(&self) -> Option<&ExtensionPopup> {
        self.peek.as_ref()?.extension.as_ref()
    }

    /// Adopt Ladybird's already running popup. No navigation or tab-strip entry is needed.
    pub(super) fn open_extension_popup(
        &mut self,
        source: TabId,
        request: u64,
        name: String,
    ) -> bool {
        let Some(profile) = self
            .page(source)
            .filter(|page| page.container().is_none())
            .map(Tab::profile)
        else {
            return false;
        };
        let Some(engine) = self.engines.get(&profile).cloned() else {
            return false;
        };
        // Extensions run only in the default profile.
        let shown = profile == ProfileId::DEFAULT && self.selection.active() == Some(source);
        if shown {
            self.dismiss_peek();
            self.reset_input();
        }
        let id = TabId::next_in(self.window.id);
        let mut page = Box::new(Tab::new(id, "about:blank".into()));
        page.engine.pending_load = None;
        page.surface.extension_popup = true;
        page.zoom_override = Some(100);
        page.set_profile(profile);
        page.set_space(self.active_space);
        self.view_setup()
            .open(&engine.batch(), &mut page, Some((source, request)));
        // The engine has no way to refuse a popup: adopting and closing it releases its native view.
        if !shown {
            engine.send(Command::Close(id));
            id.release();
            return false;
        }
        self.peek = Some(PeekState {
            page,
            source,
            origin: [0.0; 2],
            extension: Some(ExtensionPopup {
                name,
                preferred: EXTENSION_POPUP_MIN,
                bounds: None,
                ready: false,
            }),
        });
        self.sync_engine();
        true
    }

    pub(crate) fn layout_extension_popup(&mut self, id: TabId, rect: [f32; 4]) {
        if let Some(popup) = self
            .peek
            .as_mut()
            .filter(|p| p.page.id() == id)
            .and_then(|p| p.extension.as_mut())
        {
            popup.bounds = Some(rect);
            self.sync_engine();
        }
    }

    pub(crate) fn dismiss_peek(&mut self) -> bool {
        if self.peek.is_none() {
            return false;
        }
        self.reset_input();
        if let Some(peek) = self.peek.take() {
            self.destroy_peek(peek);
        }
        true
    }

    fn destroy_peek(&self, peek: PeekState) {
        peek.page.id().release();
        if let Some(engine) = peek.page.handle(&self.engines) {
            engine.send(Command::Close(peek.page.id()));
            engine.discard_tab_updates(peek.page.id());
        }
    }

    /// The split Add to Split View puts the Peek page in and its pane there, as
    /// [`Self::promote_peek`] lays it out. `None` when the page starts a split of its own beside
    /// the page on screen, on the right.
    pub(crate) fn peek_split_pane(&self) -> Option<(Split, usize)> {
        let source = self.peek.as_ref()?.source;
        let mut split = self.displayed_split()?;
        if split.panes[0].is_none() {
            split.panes.swap(0, 1);
        }
        let side = self.link_side_in(&split, source);
        Some((
            if side < split.pane_count {
                split
            } else {
                split.grown()
            },
            side,
        ))
    }

    pub(crate) fn promote_peek(&mut self, destination: Destination) -> Option<TabId> {
        if self.extension_popup().is_some() {
            return None;
        }
        self.reset_input();
        let PeekState {
            mut page, source, ..
        } = self.peek.take()?;
        page.opener = Some(source);
        let id = page.id();
        if page.committed_url != "about:blank" && page.error.is_none() {
            self.promoted_visit = Some((
                id,
                page.profile(),
                page.committed_url.clone(),
                page.title.clone(),
            ));
        }
        let space = self
            .tab(source)
            .filter(|tab| tab.section() != crate::tab::TabSection::Favourite)
            .map_or(page.space(), Tab::space);
        let section = page.section();
        self.insert_page_in(*page, section, space);
        self.join_source_folder(id, source);
        self.apply_committed_zoom(id);
        match destination {
            Destination::Tab => {
                self.park_split();
                self.activate_tab(id);
            }
            Destination::Split => {
                // If the split picker was on the left, keep the existing right page on the left.
                if self.split.is_some_and(|split| split.panes[0].is_none()) {
                    self.swap_split();
                }
                self.place_split(id, self.link_side(source));
            }
        }
        Some(id)
    }

    /// Remembers where in tab `id`'s pane a Peek of its link starts, so the card grows from there.
    pub(crate) fn note_peek_origin(&mut self, id: TabId, point: [f32; 2]) {
        let [x, y] = if self.peek.as_ref().is_some_and(|peek| peek.page.id() == id) {
            let layout = geometry(self.window.viewport);
            [layout.x, layout.y]
        } else if let Some(split) = self.split
            && let Some(index) = split.panes().iter().position(|pane| *pane == Some(id))
        {
            let [x, y, _, _] = split.pane_rect(
                [0.0, 0.0, self.window.viewport[0], self.window.viewport[1]],
                index,
            );
            [x, y]
        } else {
            [0.0; 2]
        };
        self.record_peek_origin(id, [x + point[0], y + point[1]]);
    }

    pub(crate) fn record_peek_origin(&mut self, id: TabId, content_point: [f32; 2]) {
        self.peek_origin = Some((id, content_point));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, FakeEngine, TabUpdate, Update};

    const TARGET: &str = "https://preview.example/";
    const SOURCE: &str = "https://source.example/";

    fn browser() -> (Browser, FakeEngine, TabId) {
        let mut browser = Browser::default();
        let (engine, fake) = Engine::fake();
        browser.connect(engine);
        let source = browser.open_tab(SOURCE).unwrap();
        browser.note_dark(false);
        browser.set_viewport([1000.0, 600.0]);
        browser.poll();
        fake.commands.try_iter().for_each(drop);
        (browser, fake, source)
    }

    fn open(browser: &mut Browser, fake: &FakeEngine, source: TabId, request: u64) -> TabId {
        fake.updates
            .send(Update::Peek(source, TARGET.into(), request))
            .unwrap();
        assert!(browser.poll().changed);
        browser.peek.as_ref().unwrap().page.id()
    }

    #[test]
    fn opens_a_temporary_page_without_recording_visits() {
        let (mut browser, fake, source) = browser();
        browser.note_peek_origin(source, [24.0, 38.0]);
        let preview = open(&mut browser, &fake, source, 1);
        assert_eq!(browser.tabs().len(), 1);
        assert_eq!(browser.selection.active(), Some(source));
        assert_eq!(browser.input_page(), Some(preview));
        assert_eq!(browser.peek.as_ref().unwrap().origin, [24.0, 38.0]);
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert!(matches!(commands.first(), Some(Command::Open(id, _, _, _, _)) if *id == preview));
        assert!(
            matches!(commands.last(), Some(Command::View(id, ViewCommand::LoadPrepared { source: from, request: 1 })) if *id == preview && *from == source)
        );
        fake.updates
            .send(Update::Tab(
                preview,
                TabUpdate::NavigationCommitted(TARGET.into()),
            ))
            .unwrap();
        fake.updates
            .send(Update::Tab(preview, TabUpdate::Title("Preview".into())))
            .unwrap();
        let polled = browser.poll();
        assert!(polled.committed.is_empty());
        assert!(polled.titles.is_empty());
        assert_eq!(browser.page(preview).unwrap().title, "Preview");
    }

    #[test]
    fn replacing_a_preview_loads_from_its_view_before_closing_it() {
        let (mut browser, fake, source) = browser();
        let first = open(&mut browser, &fake, source, 1);
        fake.commands.try_iter().for_each(drop);
        let second = open(&mut browser, &fake, first, 2);
        assert_ne!(first, second);
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert_eq!(
            commands[commands.len() - 2..],
            [
                Command::View(
                    second,
                    ViewCommand::LoadPrepared {
                        source: first,
                        request: 2
                    }
                ),
                Command::Close(first)
            ]
        );
        fake.updates
            .send(Update::Tab(first, TabUpdate::Title("Stale".into())))
            .unwrap();
        browser.poll();
        assert_ne!(browser.page(second).unwrap().title, "Stale");
        assert_eq!(browser.tabs().len(), 1);
    }

    /// A shown tab of another profile, in the default profile's space.
    fn foreign_source(browser: &mut Browser) -> (TabId, ProfileId) {
        let other = crate::profiles::other_profile_id();
        browser.add_profile(other, None);
        let space = browser.active_space();
        let source = browser
            .restore_tab_into(
                SOURCE,
                "",
                false,
                crate::tab::TabSection::Regular,
                space,
                other,
            )
            .unwrap();
        browser.activate_tab(source);
        browser.poll();
        (source, other)
    }

    #[test]
    fn browses_with_the_profile_of_the_page_it_came_from() {
        let (mut browser, fake, _) = browser();
        let (source, other) = foreign_source(&mut browser);
        let preview = open(&mut browser, &fake, source, 1);
        assert_eq!(browser.page(preview).unwrap().profile(), other);
    }

    #[test]
    fn pages_opened_from_a_foreign_preview_keep_its_profile_and_its_tabs_space() {
        let (mut browser, fake, _) = browser();
        let (source, other) = foreign_source(&mut browser);
        let space = browser.tab(source).unwrap().space();
        let preview = open(&mut browser, &fake, source, 1);
        let before: Vec<_> = browser.tabs().iter().map(Tab::id).collect();
        fake.commands.try_iter().for_each(drop);
        for update in [
            Update::NewTab(preview, "https://new.example/".into(), 2, false),
            Update::Popup(preview, 3, false, false),
            Update::SourceTab(preview, 4, false),
        ] {
            fake.updates.send(update).unwrap();
        }
        browser.poll();

        let opened: Vec<_> = browser
            .tabs()
            .iter()
            .filter(|tab| !before.contains(&tab.id()))
            .collect();
        assert_eq!(opened.len(), 3);
        for tab in &opened {
            assert_eq!((tab.space(), tab.profile()), (space, other));
        }
        let link = opened
            .iter()
            .find(|tab| tab.url == "https://new.example/")
            .unwrap();
        assert_eq!(
            link.link_source,
            Some(source),
            "Back returns to a tab that outlives the preview"
        );
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert!(commands.contains(&Command::View(
            link.id(),
            ViewCommand::LoadPrepared {
                source: preview,
                request: 2
            }
        )));
        for expected in [3, 4] {
            assert!(commands.iter().any(|command| matches!(
                command,
                Command::AdoptPopup { source, request, .. }
                    if *source == preview && *request == expected
            )));
        }
    }

    #[test]
    fn an_unwanted_extension_popup_is_released_and_leaves_the_preview_open() {
        let (mut browser, fake, late) = browser();
        let (foreign, _) = foreign_source(&mut browser);
        let preview = open(&mut browser, &fake, foreign, 1);
        // One from another profile's page, and one whose tab is no longer the active one.
        for (source, request) in [(foreign, 2), (late, 3)] {
            fake.commands.try_iter().for_each(drop);
            fake.updates
                .send(Update::ExtensionPopup(source, request, "Example".into()))
                .unwrap();
            browser.poll();
            assert!(browser.extension_popup().is_none());
            assert_eq!(browser.input_page(), Some(preview));
            let commands: Vec<_> = fake.commands.try_iter().collect();
            let adopted = commands
                .iter()
                .find_map(|command| match command {
                    Command::AdoptPopup {
                        source: from, tab, ..
                    } if *from == source => Some(*tab),
                    _ => None,
                })
                .unwrap();
            assert!(commands.contains(&Command::Close(adopted)));
        }
    }

    #[test]
    fn dismisses_once_and_leaves_the_source_intact() {
        let (mut browser, fake, source) = browser();
        let preview = open(&mut browser, &fake, source, 1);
        fake.commands.try_iter().for_each(drop);
        assert!(browser.dismiss_peek());
        assert!(!browser.dismiss_peek());
        assert_eq!(
            fake.commands.try_iter().collect::<Vec<_>>(),
            [Command::Close(preview)]
        );
        assert_eq!(browser.input_page(), Some(source));
        assert_eq!(browser.tabs()[0].url, SOURCE);
        assert_eq!(browser.recent_tabs(), [source]);
    }

    #[test]
    fn promotion_keeps_the_latest_thumbnail_without_waiting_for_another_frame() {
        use crate::engine::Thumbnail;
        use std::sync::Arc;

        let (mut browser, fake, source) = browser();
        let preview = open(&mut browser, &fake, source, 1);
        let page = browser
            .page(preview)
            .unwrap()
            .surface
            .preview_source
            .clone();
        let pixels = Arc::new(elaris_ui::Pixels::new());
        let old = Arc::new(elaris_ui::Pixels::new());
        for (revision, frame) in [(page.revision(), &pixels), (page.revision() + 1, &old)] {
            fake.updates
                .send(Update::Thumbnail(
                    preview,
                    Thumbnail {
                        source: page.clone(),
                        revision,
                        pixels: Arc::downgrade(frame),
                    },
                ))
                .unwrap();
        }
        browser.poll();
        assert_eq!(browser.promote_peek(Destination::Tab), Some(preview));
        assert!(Arc::ptr_eq(&browser.thumbnail(preview).unwrap(), &pixels));
        assert!(browser.thumbnail(source).is_none());
    }

    #[test]
    fn promotes_the_same_live_view_into_a_tab_and_records_its_visit() {
        let (mut browser, fake, source) = browser();
        let preview = open(&mut browser, &fake, source, 1);
        fake.updates
            .send(Update::Tab(
                preview,
                TabUpdate::NavigationCommitted(TARGET.into()),
            ))
            .unwrap();
        browser.poll();
        let surface = browser.page(preview).unwrap().surface.clone();
        fake.commands.try_iter().for_each(drop);
        assert_eq!(browser.promote_peek(Destination::Tab), Some(preview));
        assert!(browser.peek.is_none());
        assert_eq!(browser.selection.active(), Some(preview));
        assert_eq!(browser.tabs().len(), 2);
        assert_eq!(browser.tab(preview).unwrap().surface, surface);
        assert_eq!(
            browser.poll().committed,
            [(
                preview,
                elaris_core::context::ProfileId::DEFAULT,
                TARGET.into(),
                String::new()
            )]
        );
        assert!(fake.commands.try_iter().all(|command| matches!(
            command,
            Command::View(
                _,
                ViewCommand::Resize { .. } | ViewCommand::Visible(_) | ViewCommand::Focus(_)
            )
        )));
    }

    #[test]
    fn promotes_to_the_right_pane_and_leaves_replaced_tabs_open() {
        let (mut browser, fake, source) = browser();
        let first = open(&mut browser, &fake, source, 1);
        assert_eq!(browser.promote_peek(Destination::Split), Some(first));
        assert_eq!(browser.visible_tabs(), [Some(source), Some(first)]);
        let second = open(&mut browser, &fake, first, 2);
        assert_eq!(browser.promote_peek(Destination::Split), Some(second));
        // A full split keeps the pane Peek opened from and replaces its neighbour.
        assert_eq!(browser.visible_tabs(), [Some(second), Some(first)]);
        assert_eq!(browser.selection.active(), Some(second));
        assert!(browser.tab(source).is_some());
        assert!(browser.peek.is_none());
    }

    #[test]
    fn promotes_to_the_right_when_the_left_pane_is_a_picker() {
        let (mut browser, fake, source) = browser();
        browser.begin_split(source, 1);
        assert_eq!(browser.visible_tabs(), [None, Some(source)]);
        let preview = open(&mut browser, &fake, source, 1);
        assert_eq!(browser.promote_peek(Destination::Split), Some(preview));
        assert_eq!(browser.visible_tabs(), [Some(source), Some(preview)]);
    }

    #[test]
    fn discards_unsupported_requests_and_reports_load_errors_inline() {
        let (mut browser, fake, source) = browser();
        fake.updates
            .send(Update::Peek(source, "javascript:void(0)".into(), 1))
            .unwrap();
        assert!(!browser.poll().changed);
        assert_eq!(
            fake.commands.try_iter().collect::<Vec<_>>(),
            [Command::View(source, ViewCommand::DiscardPrepared(1))]
        );
        let preview = open(&mut browser, &fake, source, 2);
        fake.updates
            .send(Update::Tab(preview, TabUpdate::LoadError("Offline".into())))
            .unwrap();
        assert!(browser.poll().changed);
        assert_eq!(
            browser.page(preview).unwrap().error.as_deref(),
            Some("Offline")
        );
        assert!(browser.active_tab().unwrap().error.is_none());
    }

    fn split_pair(browser: &mut Browser, source: TabId) -> TabId {
        let other = browser.open_tab("https://other.example/").unwrap();
        browser.place_split(other, 1);
        browser.activate_tab(source);
        assert_eq!(browser.visible_tabs(), [Some(source), Some(other)]);
        other
    }

    #[test]
    fn opening_in_a_new_tab_keeps_the_split_for_later() {
        for from_right in [false, true] {
            let (mut browser, fake, source) = browser();
            let other = split_pair(&mut browser, source);
            let from = if from_right { other } else { source };
            browser.activate_tab(from);
            let preview = open(&mut browser, &fake, from, 1);
            assert_eq!(browser.promote_peek(Destination::Tab), Some(preview));
            assert_eq!(browser.visible_tabs(), [Some(preview), None]);
            browser.activate_tab(from);
            assert_eq!(browser.visible_tabs(), [Some(source), Some(other)]);
        }
    }

    #[test]
    fn adding_to_a_split_below_the_limit_adds_a_pane() {
        for from_right in [false, true] {
            let (mut browser, fake, source) = browser();
            browser.split_view_limit = 3;
            let other = split_pair(&mut browser, source);
            let from = if from_right { other } else { source };
            browser.activate_tab(from);
            let preview = open(&mut browser, &fake, from, 1);
            assert_eq!(browser.promote_peek(Destination::Split), Some(preview));
            assert_eq!(
                browser.visible_tabs(),
                [Some(source), Some(other), Some(preview)]
            );
        }
    }

    #[test]
    fn the_promoted_pane_is_known_before_promotion() {
        let (mut browser, fake, source) = browser();
        browser.split_view_limit = 4;
        let other = split_pair(&mut browser, source);
        let third = browser.open_tab("https://third.example/").unwrap();
        assert!(browser.add_split_pane(false));
        browser.place_split(third, 2);
        browser.activate_tab(source);
        let preview = open(&mut browser, &fake, source, 1);
        let (expected, index) = browser.peek_split_pane().unwrap();
        assert_eq!(index, 3);

        assert_eq!(browser.promote_peek(Destination::Split), Some(preview));
        let split = browser.displayed_split().unwrap();
        assert_eq!(
            split.panes(),
            [Some(source), Some(other), Some(third), Some(preview)]
        );
        assert_eq!(split.panes()[index], Some(preview));
        let viewport = [0.0, 0.0, 1200.0, 800.0];
        assert_eq!(
            split.pane_rect(viewport, index),
            expected.pane_rect(viewport, index)
        );
    }

    #[test]
    fn adding_to_a_full_split_never_replaces_the_source_pane() {
        let (mut browser, fake, source) = browser();
        let other = split_pair(&mut browser, source);
        browser.activate_tab(other);
        let preview = open(&mut browser, &fake, other, 1);
        // A preview opened from inside Peek still belongs to the pane that opened the first one.
        let nested = open(&mut browser, &fake, preview, 2);
        assert_eq!(browser.promote_peek(Destination::Split), Some(nested));
        assert_eq!(browser.visible_tabs(), [Some(nested), Some(other)]);
        assert!(browser.tab(source).is_some());
    }
}
