// SPDX-License-Identifier: GPL-3.0-only

use crate::shortcuts::Shortcut;
use crate::site_controls::SiteControlAction;
use crate::ui::components::controls::CommandHint;
use crate::ui::components::menu::{Menu, MenuItem, Submenu, context_menu, native_menus};
use crate::ui::components::tab_panel::menu_identity;
use crate::ui::icons;
use crate::ui::theme;
use elaris::engine_api::{Edit, LinkClick, MediaAction, MediaMenu, PageMenu};
use elaris_core::settings::{PageStyle, PeekClick};
use elaris_ui::FileDialogOptions;
use elaris_ui::tok::type_;
use elaris_ui::{El, Icon, Mods, PointerPress, Tx, el, icon, row, text};

mod extensions;

use crate::{
    app::{AppState, CopySource},
    browser::peek::link_click,
    engine::ViewCommand,
    tab::{Tab, TabId},
    ui::theme::Theme,
};

/// The menu's key, which the native page menu shares for the same highlight and dismissal.
pub(crate) const KEY: &str = "page-context-menu";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Opener {
    Key,
    Pointer(PointerPress, u64),
}

#[derive(Default)]
pub(crate) struct PageMenuState {
    /// A page may cancel a context menu without replying, so only the latest opener waits.
    pub(super) pending: Option<(TabId, Opener)>,
    current: Option<(TabId, PointerPress, PageMenu)>,
    /// A system popup snapshots its rows once. Give Reader a short head start.
    pub(crate) reader_deadline: Option<f64>,
    /// A menu on a native page, which Elaris builds without asking the engine.
    internal: Option<(TabId, PointerPress)>,
    /// Where in the page the menu opened, for a Peek of its link to grow from.
    pub(super) point_in_page: [f32; 2],
}
impl PageMenuState {
    /// A reply for another tab or press leaves the pending opener waiting.
    pub(crate) fn receive(&mut self, id: TabId, menu: PageMenu) -> bool {
        let Some((owner, Opener::Pointer(point, press))) = self.pending else {
            return false;
        };
        if owner != id || press != menu.press {
            return false;
        }
        self.pending = None;
        self.show(id, point, menu);
        true
    }

    fn show(&mut self, owner: TabId, point: PointerPress, mut menu: PageMenu) {
        menu.highlight_url = menu.highlight_url.filter(|url| {
            opens_elsewhere(url)
                && reqwest::Url::parse(url).is_ok_and(|address| {
                    address.username().is_empty() && address.password().is_none()
                })
        });
        self.reader_deadline = None;
        self.current = Some((owner, point, menu));
    }

    #[cfg(test)]
    pub(crate) fn show_for_capture(&mut self, tab: TabId, point: PointerPress, menu: PageMenu) {
        self.pending = Some((tab, Opener::Pointer(point, menu.press)));
        assert!(self.receive(tab, menu));
    }

    #[cfg(test)]
    pub(crate) fn show_internal_for_capture(&mut self, tab: TabId, point: PointerPress) {
        self.open_internal(tab, point);
    }

    pub(crate) fn open(&self) -> bool {
        self.current.is_some() || self.internal.is_some()
    }

    pub(crate) fn has_page_actions(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|(_, _, info)| info.url.is_empty() && info.media.is_none())
    }

    /// Whether tab `id` has a menu open or is waiting for one.
    pub(crate) fn belongs_to(&self, id: TabId) -> bool {
        [
            self.pending.map(|(owner, _)| owner),
            self.current.as_ref().map(|(owner, ..)| *owner),
            self.internal.map(|(owner, _)| owner),
        ]
        .contains(&Some(id))
    }

    /// Whether the menu the engine answered `request` with is still open on tab `id`.
    fn answers(&self, id: TabId, request: u64) -> bool {
        self.current
            .as_ref()
            .is_some_and(|(owner, _, menu)| *owner == id && menu.request == request)
    }

    /// Whether the menu opened at `point` on the native page in tab `id` is still open.
    pub(crate) fn internal_at(&self, id: TabId, point: PointerPress) -> bool {
        self.internal == Some((id, point))
    }

    pub(super) fn open_internal(&mut self, id: TabId, point: PointerPress) {
        *self = Self {
            internal: Some((id, point)),
            ..Self::default()
        };
    }
}

impl AppState {
    pub(crate) fn cancel_pending_key_menu(&mut self, _: &mut Tx) {
        if matches!(self.page_menu.pending, Some((_, Opener::Key))) {
            self.page_menu.pending = None;
        }
    }

    pub(crate) fn dismiss_page_menu(&mut self) {
        self.page_menu = Default::default();
        self.open_menu_submenu = None;
    }

    /// Opens the menu the engine built for tab `id`, at the pending press or where the engine
    /// placed a menu a key opened. That menu takes the keyboard.
    pub(crate) fn receive_page_menu(&mut self, id: TabId, menu: PageMenu, tx: &mut Tx) -> bool {
        let Some(pixels) = menu.key_point else {
            return self.page_menu.receive(id, menu);
        };
        if self.page_menu.pending != Some((id, Opener::Key)) {
            return false;
        }
        self.page_menu.pending = None;
        // Rune retains the focused element when the window loses focus.
        if !self.browser.page_focused()
            || self.browser.input_page() != Some(id)
            || tx.focused() != Some(super::page_focus_key(&self.browser))
        {
            return false;
        }
        let [left, top] = super::page_origin(self);
        let [x, y] = pixels.map(|pixel| pixel as f32 / self.browser.scale());
        let point = PointerPress {
            x: left + x,
            y: top + y,
        };
        self.dismiss_find();
        self.page_menu.show(id, point, menu);
        self.page_menu.point_in_page = [x, y];
        tx.focus_when_shown(format!("{KEY}-menu"), true);
        true
    }

    /// Whether the page menu the engine answered `request` with is still open on tab `id`, and
    /// the page is still in front.
    pub(crate) fn page_menu_answers(&self, id: TabId, request: u64) -> bool {
        self.page_menu.answers(id, request) && in_front(self, id)
    }
}

/// Whether tab `id` is the active one, with neither the omnibox nor Reader View over its page.
fn in_front(state: &AppState, id: TabId) -> bool {
    let active = state.browser.active_tab();
    active.is_some_and(|tab| tab.id() == id && !tab.reading()) && !state.omnibox.open
}

/// The name a saved file starts with: the last path segment of its address, without query or
/// fragment, or `fallback` when the address ends in a slash.
fn file_name(url: &str, fallback: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

/// Asks where to save `url`, then downloads it there in `profile`, the page's.
fn save_as(
    title: &'static str,
    url: String,
    profile: crate::tab::Site,
    fallback: &'static str,
    tx: &mut Tx,
) {
    let options = FileDialogOptions {
        title: title.into(),
        file_name: Some(file_name(&url, fallback)),
        ..Default::default()
    };
    tx.save_file(options, move |s: &mut AppState, result, _| {
        let path = match result {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                elaris_core::log::warn!("ui", "save dialog failed: {error}");
                return;
            }
        };
        let request = elaris_core::downloads::Request::new(url.clone()).destination(path);
        if let Err(error) = s.browser.start_download(request, profile.clone()) {
            elaris_core::log::warn!("ui", "cannot start the download: {error}");
        }
    });
}

/// Whether a link can open by its address in another window or tab. Ladybird keeps every other
/// link, such as `javascript:` or `elaris:`, to the page it was clicked on.
fn opens_elsewhere(url: &str) -> bool {
    matches!(
        url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase()),
        Some(scheme) if matches!(scheme.as_str(), "http" | "https" | "file")
    )
}

/// The selection as one line for a search, and as a short label quoting it.
fn search_text(selection: &str) -> Option<(String, String)> {
    const LABEL_CHARS: usize = 24;
    let query = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    if query.is_empty() {
        return None;
    }
    let mut quoted: String = query.chars().take(LABEL_CHARS).collect();
    if quoted.len() < query.len() {
        quoted.push('…');
    }
    Some((query, quoted))
}

/// Runs `action` while tab `id` is still the active one, returns focus to the page, then closes
/// the menu.
fn act(
    id: TabId,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> impl Fn(&mut AppState, &mut Tx) + 'static {
    move |s, tx| {
        if in_front(s, id) {
            tx.focus(crate::ui::viewport::focus_key(&s.browser), false);
            action(s, tx);
        }
        s.dismiss_page_menu();
        tx.animated();
    }
}

fn item(id: TabId, label: &str, action: impl Fn(&mut AppState, &mut Tx) + 'static) -> MenuItem {
    MenuItem::new(label).on_select_tx(act(id, action))
}

/// Adds the page's mark, title and host above `menu`'s rows, and Back, Forward and Reload
/// buttons leading them. A platform menu has no band, so it leads with the three as rows.
pub(crate) fn with_header(
    state: &AppState,
    menu: Menu,
    tab: &Tab,
    theme: &Theme,
    back: bool,
) -> Menu {
    if native_menus(state) {
        let id = tab.id();
        return menu
            .item(
                item(id, "Back", move |s, _| s.browser.go_back(id))
                    .icon(&icons::BACK)
                    .shortcut_of(Shortcut::Back)
                    .disabled(!back),
            )
            .item(
                item(id, "Forward", move |s, _| s.browser.go_forward(id))
                    .icon(&icons::FORWARD)
                    .shortcut_of(Shortcut::Forward)
                    .disabled(!tab.can_go_forward),
            )
            .item(
                item(id, "Reload", move |s, _| s.browser.reload(id))
                    .icon(&icons::RELOAD)
                    .shortcut_of(Shortcut::Reload),
            );
    }
    menu.header(
        menu_identity(KEY, tab, theme),
        Some(navigation(tab, theme, back)),
        theme::MENU_IDENTITY_HEIGHT + theme::MENU_NAV_HEIGHT + theme::MENU_NAV_GAP,
    )
}

fn navigation(tab: &Tab, theme: &Theme, back: bool) -> El {
    let id = tab.id();
    // Equal buttons that fit the longest label in the interface font, and share any spare width.
    let label = ["Back", "Forward", "Reload"]
        .map(|label| elaris_ui::text::advance(label, type_::BODY))
        .into_iter()
        .fold(0.0, f32::max)
        .ceil();
    let width = label + theme::MENU_ICON + theme::MENU_ICON_GAP + 2.0 * theme::MENU_NAV_PADDING;
    row()
        .key(format!("{KEY}-navigation"))
        .gap(theme::MENU_NAV_GAP)
        .pb(theme::MENU_NAV_GAP)
        .child(nav_button(
            "Back",
            &icons::BACK,
            back,
            Shortcut::Back,
            (width, theme),
            act(id, move |s, _| s.browser.go_back(id)),
        ))
        .child(nav_button(
            "Forward",
            &icons::FORWARD,
            tab.can_go_forward,
            Shortcut::Forward,
            (width, theme),
            act(id, move |s, _| s.browser.go_forward(id)),
        ))
        .child(nav_button(
            "Reload",
            &icons::RELOAD,
            true,
            Shortcut::Reload,
            (width, theme),
            act(id, move |s, _| s.browser.reload(id)),
        ))
}

/// One of the header's equal-width buttons. A disabled one keeps its fill and dims its content.
fn nav_button(
    label: &'static str,
    glyph: &'static Icon,
    enabled: bool,
    command: Shortcut,
    (width, theme): (f32, &Theme),
    press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let owner = format!("{KEY}-nav-{label}");
    let style = theme.menu_style(true);
    let content = if enabled { 1.0 } else { theme.disabled_opacity };
    let glyph_content = icon(glyph, theme::MENU_ICON).color(theme.icon);
    let button = row()
        .key(owner.clone())
        .role("button")
        .label(label)
        .command_hint(command)
        .min_w(width)
        .grow(1.0)
        .h(theme::MENU_NAV_HEIGHT)
        .gap(theme::MENU_ICON_GAP)
        .center()
        .radius(if style.context {
            style.row_radius()
        } else {
            theme::MENU_NAV_RADIUS
        })
        .continuous_corners()
        .fill(theme.overlay_control)
        .disabled(!enabled)
        .focusable(enabled)
        .child(glyph_content.opacity(content).a11y_hidden())
        .child(
            text(label)
                .font(type_::BODY)
                .color(theme.text)
                .opacity(content)
                .single_line()
                .a11y_hidden(),
        );
    if !enabled {
        return button;
    }
    button
        .hover(theme.overlay_control_hover)
        .focus_highlight(theme.overlay_control_hover)
        .on_press_tx(press)
}

pub(crate) fn view(state: &AppState, theme: &Theme, layer: &mut Vec<El>) {
    if let Some((id, point)) = state.page_menu.internal {
        crate::ui::internal::context_menu(state, id, point, theme, layer);
        return;
    }
    let Some((id, point, info)) = &state.page_menu.current else {
        return;
    };
    let Some(tab) = state.browser.active_tab().filter(|tab| tab.id() == *id) else {
        return;
    };
    let id = *id;
    let request = info.request;
    let page_actions = state.page_menu.has_page_actions();
    let selected = !info.selection.is_empty() || info.has_highlight_range;
    if state.page_menu.reader_deadline.is_some() {
        return;
    }
    let point = info
        .key_point
        .and_then(|pixels| crate::ui::devtools::responsive::page_point(state, pixels))
        .map_or(*point, |[x, y]| PointerPress { x, y });
    let mut menu = context_menu(KEY, el(), Some(point), crate::ui::window::size(state)[1])
        .native(move |s| s.page_menu.answers(id, request))
        .focus_return(super::page_focus_key(&state.browser))
        .on_close(|s: &mut AppState| s.dismiss_page_menu());
    let edits = selected || info.editable;
    if let Some(media) = info.media {
        menu = media_items(menu, id, media).separator();
    }
    if !info.url.is_empty() {
        menu = address_items(menu, state, tab, info);
    } else if page_actions {
        menu = with_header(state, menu, tab, theme, state.browser.can_go_back(tab))
            .item(
                item(id, "Reload Without Cache", move |s, _| {
                    s.browser.reload_bypassing_cache(id)
                })
                .icon(&icons::RELOAD_FRESH)
                .shortcut_of(Shortcut::ReloadBypassingCache),
            )
            .separator();
        menu = bookmark_item(menu, state, tab)
            .item(
                item(id, "Take Screenshot", move |s, _| {
                    s.browser.take_screenshot(id, false)
                })
                .icon(&icons::CAMERA),
            )
            .item(
                item(id, "Screenshot Full Page", move |s, _| {
                    s.browser.take_screenshot(id, true)
                })
                .icon(&icons::FULL_PAGE),
            );
        menu = crate::ui::profiles::container_menu(
            state,
            menu,
            CopySource::Link { tab: id, request },
            &tab.url,
        )
        .separator();
        menu = translation_items(menu, tab);
        let reader = crate::ui::reader::action(state).filter(|(target, _)| *target == id);
        let label = reader.map_or(SiteControlAction::Reader.label(), |(_, label)| label);
        menu = menu
            .item(
                item(id, label, move |s, tx| crate::ui::reader::toggle(s, id, tx))
                    .icon(&icons::BOOK)
                    .disabled(reader.is_none()),
            )
            .nested(page_style(state, id).icon(&icons::PALETTE));
    }
    if edits {
        if page_actions || !info.url.is_empty() {
            menu = menu.separator();
        }
        menu = edit_items(menu, state, id, info, selected);
    }
    if info.url.is_empty() {
        menu = menu.item(
            item(id, "Select All", move |s, _| {
                s.browser.send(id, ViewCommand::Edit(Edit::SelectAll))
            })
            .icon(&icons::SELECT_ALL)
            .edit_shortcut("Select All"),
        );
        if state.is_mini() {
            menu = menu
                .item(item(id, "Open in Elaris", crate::app::open_in_browser).icon(&icons::OPEN));
        }
    }
    menu = extensions::add(menu, id, &info.extensions, native_menus(state));
    let inspect = info.can_inspect_element && !state.is_mini();
    if page_actions || inspect {
        menu = menu.separator();
    }
    if page_actions {
        menu = menu.item(
            item(id, "View Page Source", move |s, _| {
                s.browser.view_source(id)
            })
            .icon(&icons::CODE)
            .shortcut_of(Shortcut::ViewSource),
        );
    }
    if inspect {
        // No shortcut: the Developer Tools key opens the tools without picking this element.
        menu = menu.item(
            item(id, "Inspect Element", move |s, tx| {
                tx.instant();
                s.browser.toggle_devtools(id, true);
            })
            .icon(&icons::INSPECT),
        );
    }
    menu.build(state, theme, layer);
}

fn media_items(menu: Menu, id: TabId, media: MediaMenu) -> Menu {
    let send = move |label, glyph, action| {
        item(id, label, move |s, _| {
            s.browser.send(id, ViewCommand::MediaAction(action))
        })
        .icon(glyph)
    };
    let (play, play_glyph) = if media.playing {
        ("Pause", &icons::PAUSE)
    } else {
        ("Play", &icons::RESUME)
    };
    let (mute, mute_glyph) = if media.muted {
        ("Unmute", &icons::AUTOPLAY)
    } else {
        ("Mute", &icons::MUTED)
    };
    let menu = menu
        .item(send(play, play_glyph, MediaAction::TogglePlay))
        .item(send(mute, mute_glyph, MediaAction::ToggleMute));
    if !media.can_enter_picture_in_picture && !media.in_picture_in_picture {
        return menu;
    }
    let label = if media.in_picture_in_picture {
        "Exit Picture in Picture"
    } else {
        "Picture in Picture"
    };
    menu.item(send(
        label,
        &icons::PICTURE_IN_PICTURE,
        MediaAction::TogglePictureInPicture,
    ))
}

/// What the menu offers for a link or resource: open it, then save or copy it.
fn address_items(mut menu: Menu, state: &AppState, tab: &Tab, info: &PageMenu) -> Menu {
    let id = tab.id();
    let request = info.request;
    let url = info.url.clone();
    let label = if info.image {
        "Open Image in New Tab"
    } else {
        "Open Link in New Tab"
    };
    let mut open = item(id, label, move |s, _| {
        s.browser.send(
            id,
            ViewCommand::OpenContext {
                request,
                new_tab: true,
            },
        )
    })
    .icon(&icons::OPEN_TAB);
    let destinations = !info.image && opens_elsewhere(&url);
    // Media has a resource URL, but modifier-clicks only follow links.
    let clicks = (destinations && info.media.is_none()).then(|| state.browser.peek_click_in(id));
    if clicks.is_some() {
        open = open.hint(click_hint("Ctrl", "⌘"));
    }
    menu = menu.item(open);
    if destinations {
        let source = CopySource::Link { tab: id, request };
        menu = link_destinations(menu, state, id, request, &url, clicks).separator();
        menu = crate::ui::profiles::container_menu(state, menu, source, &url);
        menu = secondary_link_actions(menu, id, request, &url, clicks).separator();
    }
    // Private windows keep nothing on disk they weren't asked to, and only web addresses
    // download.
    if !state.browser.private && elaris_core::downloads::web(&url) {
        let (label, title, fallback) = if info.image {
            ("Save Image As…", "Save Image As", "image")
        } else {
            ("Save Link As…", "Save Link As", "download")
        };
        let save_url = url.clone();
        let profile = tab.site();
        menu = menu.item(
            item(id, label, move |_, tx| {
                save_as(title, save_url.clone(), profile.clone(), fallback, tx)
            })
            .icon(&icons::DOWNLOAD),
        );
        if info.image {
            menu = menu.separator();
        }
    }
    if info.copyable_image {
        menu = menu.item(
            item(id, "Copy Image", move |s, _| {
                s.browser.send(id, ViewCommand::CopyContextImage(request))
            })
            .icon(&icons::COPY),
        );
    }
    let (label, address) = if info.image {
        ("Copy Image Address", url.clone())
    } else {
        ("Copy Link Address", crate::clean_link::for_copy(&url))
    };
    let cleaned = address != url;
    menu = menu.item(item(id, label, move |_, tx| tx.copy(&address)).icon(&icons::LINK));
    if cleaned {
        menu = menu
            .item(item(id, "Copy Original Link", move |_, tx| tx.copy(&url)).icon(&icons::LINK));
    }
    menu
}

/// Cut, Copy and Paste, with what else the selected text offers.
fn edit_items(
    mut menu: Menu,
    state: &AppState,
    id: TabId,
    info: &PageMenu,
    selected: bool,
) -> Menu {
    let request = info.request;
    let edit = |label, glyph, action: Edit| {
        item(id, label, move |s, _| {
            s.browser.send(id, ViewCommand::Edit(action.clone()))
        })
        .icon(glyph)
        .edit_shortcut(label)
    };
    if selected && info.editable {
        menu = menu.item(edit("Cut", &icons::CUT, Edit::Cut));
    }
    if selected {
        // The page copies its own selection: the menu's text has no line breaks or formatting.
        menu = menu.item(edit("Copy", &icons::COPY, Edit::Copy));
    }
    if info.editable {
        menu = menu.item(
            item(id, "Paste", move |_, tx| super::paste(id, false, tx))
                .icon(&icons::PASTE)
                .edit_shortcut("Paste"),
        );
    }
    if !selected {
        return menu;
    }
    if let Some(url) = &info.highlight_url {
        let url = crate::clean_link::for_copy(url);
        menu = menu.item(
            item(id, "Copy Link to Highlight", move |s, tx| {
                if !s.page_menu.answers(id, request) {
                    return;
                }
                tx.copy_then(url.clone(), |s: &mut AppState, copied, tx| {
                    if copied.is_err() {
                        s.toasts.show(tx, "Couldn't copy the link");
                    }
                });
            })
            .icon(&icons::LINK),
        );
    }
    if let Some((query, quoted)) = search_text(&info.selection) {
        let engine = state.page_search_label(id);
        let engine = elaris_core::address::name_after_search(&engine);
        menu = menu.item(
            item(
                id,
                &format!("Search {engine} for \u{201c}{quoted}\u{201d}"),
                move |s, _| {
                    if let Err(error) = s.search_from_page(id, &query) {
                        s.address_error = Some(error.to_string());
                    }
                },
            )
            .icon(&icons::SEARCH),
        );
    }
    menu
}

/// "Page Style", the choice Settings offers under Appearance. Connected tabs need pages edge to
/// edge, so the choices are disabled with them.
pub(crate) fn page_style(state: &AppState, id: TabId) -> Submenu {
    Submenu::new("Page Style").items(PageStyle::ALL.map(|style| {
        item(id, style.label(), move |s, _| s.set_page_style(style))
            .checked(state.page_style() == style)
            .disabled(state.connected_tabs())
    }))
}

/// The page's translation choices, as the address field's translate button offers them.
fn translation_items(mut menu: Menu, tab: &Tab) -> Menu {
    if !crate::ui::translate::offered(tab) {
        return menu;
    }
    let id = tab.id();
    menu = menu.group_label("Translate");
    for choice in crate::ui::translate::choices(tab) {
        let (checked, enabled) = (choice.checked, choice.enabled);
        let label = choice.label.clone();
        menu = menu.item(
            item(id, &label, move |s, _| s.browser.send(id, choice.command()))
                .checked(checked)
                .disabled(!enabled),
        );
    }
    menu.separator()
}

fn link_destinations(
    menu: Menu,
    state: &AppState,
    id: TabId,
    request: u64,
    url: &str,
    clicks: Option<PeekClick>,
) -> Menu {
    let private = state.browser.private;
    let window_url = url.to_owned();
    let mut window = item(id, "Open Link in New Window", move |state, tx| {
        state.open_link_window(id, &window_url, private, tx);
    })
    .icon(&icons::OPEN);
    if let Some(setting) = clicks {
        window = with_link_click(window, setting, LinkClick::Window);
    }
    let mut menu = menu.item(window);
    let split_url = url.to_owned();
    menu = menu.item(
        item(id, "Open Link in Split View", move |s, tx| {
            s.split_context_link(id, split_url.clone(), request);
            tx.focus(crate::ui::viewport::focus_key(&s.browser), false);
        })
        .icon(&icons::SPLIT_VIEW),
    );
    if !private {
        let private_url = url.to_owned();
        menu = menu.item(
            item(id, "Open Link in Incognito Window", move |state, tx| {
                state.open_link_window(id, &private_url, true, tx);
            })
            .icon(&icons::LOCK),
        );
    }
    menu
}

/// A click on a link with keys held, as this platform writes it.
fn click_hint(keys: &str, macos: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{macos}Click")
    } else {
        format!("{keys}+Click")
    }
}

/// The click that opens a link this way under the current Peek setting.
fn with_link_click(item: MenuItem, setting: PeekClick, click: LinkClick) -> MenuItem {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    let hint = [(shift, "Shift", "⇧"), (alt, "Alt", "⌥")]
        .into_iter()
        .find(|(mods, ..)| link_click(setting, *mods) == click);
    match hint {
        Some((_, keys, macos)) => item.hint(click_hint(keys, macos)),
        None => item,
    }
}

fn secondary_link_actions(
    menu: Menu,
    id: TabId,
    request: u64,
    url: &str,
    clicks: Option<PeekClick>,
) -> Menu {
    let mini_url = url.to_owned();
    let mut mini = item(id, "Open Link in Mini Window", move |s, _| {
        s.browser.send(id, ViewCommand::PrepareContext(request));
        s.open_prepared_link(id, mini_url.clone(), request, true);
    })
    .icon(&icons::PICTURE_IN_PICTURE);
    let mut peek = item(id, "Peek Link", move |s, _| {
        let point = s.page_menu.point_in_page;
        s.browser.peek_context_link(id, point, request);
    })
    .icon(&icons::EYE);
    if let Some(setting) = clicks {
        mini = mini.hint(click_hint("Ctrl+Alt", "⌥⌘"));
        peek = with_link_click(peek, setting, LinkClick::Peek);
    }
    menu.item(mini).item(peek)
}

/// Bookmarks the page, or removes its bookmark, as the tab menu does.
fn bookmark_item(menu: Menu, state: &AppState, tab: &Tab) -> Menu {
    let id = tab.id();
    let bookmarked = state.is_bookmarked(tab).then(|| tab.url.clone());
    let unmarked = bookmarked.is_none();
    let glyph = if bookmarked.is_some() {
        &icons::STAR_FILLED
    } else {
        &icons::STAR
    };
    menu.item(
        item(
            id,
            if bookmarked.is_some() {
                "Remove Bookmark"
            } else {
                "Bookmark Page"
            },
            move |s, tx| match &bookmarked {
                Some(url) => s.remove_tab_bookmark(id, url, tx),
                None => s.bookmark_tab_with_toast(id, false, tx),
            },
        )
        .icon(glyph)
        // On a bookmarked page the shortcut edits the bookmark instead.
        .shortcut_if(unmarked, Shortcut::BookmarkPage),
    )
}
