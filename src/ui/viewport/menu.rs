// SPDX-License-Identifier: GPL-3.0-only

use crate::ui::components::menu::{Menu, MenuItem, context_menu, native_menus};
use crate::ui::components::tab_panel::{tab_labels, tab_symbol};
use crate::ui::icons;
use crate::ui::theme;
use elaris::engine_api::{Edit, MediaAction, PageMenu};
use elaris_core::settings::PageStyle;
use elaris_ui::FileDialogOptions;
use elaris_ui::tok::type_;
use elaris_ui::{El, Icon, PointerPress, Tx, col, el, icon, row, text};

mod extensions;

use crate::{
    app::AppState,
    engine::ViewCommand,
    tab::{Tab, TabId},
    ui::theme::Theme,
};

/// The menu's key, which the native page menu shares for the same highlight and dismissal.
pub(crate) const KEY: &str = "page-context-menu";

#[derive(Default)]
pub(crate) struct PageMenuState {
    pub(super) anchor: Option<(TabId, PointerPress)>,
    current: Option<(TabId, PointerPress, PageMenu)>,
    /// A menu on a native page, which Elaris builds without asking the engine.
    internal: Option<(TabId, PointerPress)>,
    /// Where in the page the menu opened, for a Peek of its link to grow from.
    pub(super) point_in_page: [f32; 2],
}
impl PageMenuState {
    /// Opens the menu the engine built for tab `id`, if it answers the pending press.
    pub(crate) fn receive(&mut self, id: TabId, menu: PageMenu) -> bool {
        let Some((owner, point)) = self.anchor.take().filter(|(owner, _)| *owner == id) else {
            return false;
        };
        self.current = Some((owner, point, menu));
        true
    }

    pub(crate) fn open(&self) -> bool {
        self.current.is_some() || self.internal.is_some()
    }

    pub(super) fn open_internal(&mut self, id: TabId, point: PointerPress) {
        *self = Self {
            internal: Some((id, point)),
            ..Self::default()
        };
    }
}

impl AppState {
    pub(crate) fn dismiss_page_menu(&mut self) {
        self.page_menu = Default::default();
        self.open_menu_submenu = None;
    }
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

/// Builds a URL text fragment for a selection on a link. Existing fragments are replaced because
/// a text fragment directive belongs at the end of the URL fragment.
fn link_to_highlight(url: &str, selection: &str) -> Option<String> {
    let text = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }

    let mut result = crate::clean_link::for_copy(url.split('#').next()?);
    result.push_str("#:~:text=");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            result.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(result, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    Some(result)
}

/// Runs `action` while tab `id` is still the active one, returns focus to the page, then closes
/// the menu.
fn act(
    id: TabId,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> impl Fn(&mut AppState, &mut Tx) + 'static {
    move |s, tx| {
        if s.browser.active_tab().is_some_and(|tab| tab.id() == id) && !s.omnibox.open {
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
pub(crate) fn with_header(menu: Menu, tab: &Tab, theme: &Theme, back: bool) -> Menu {
    if native_menus() {
        let id = tab.id();
        return menu
            .item(item(id, "Back", move |s, _| s.browser.go_back(id)).disabled(!back))
            .item(
                item(id, "Forward", move |s, _| s.browser.go_forward(id))
                    .disabled(!tab.can_go_forward),
            )
            .item(item(id, "Reload", move |s, _| s.browser.reload(id)))
            .separator();
    }
    menu.header(identity(tab, theme), navigation(tab, theme, back))
}

fn identity(tab: &Tab, theme: &Theme) -> El {
    let (title, address) = tab_labels(tab);
    let mut labels = col().min_w(0.0).grow(1.0).child(
        text(title)
            .font(theme::MENU_HEADER_TITLE)
            .color(theme.text)
            .single_line()
            .truncate(),
    );
    if !address.is_empty() && address != title {
        labels = labels.child(
            text(address)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .single_line()
                .truncate(),
        );
    }
    row()
        .key(format!("{KEY}-identity"))
        .padding(theme::MENU_HEADER_PADDING)
        .gap(theme::MENU_ROW_PADDING)
        .center_y()
        .a11y_hidden()
        .child(
            el().size(theme::MENU_HEADER_TILE, theme::MENU_HEADER_TILE)
                .center()
                .radius(theme::MENU_ITEM_RADIUS)
                .continuous_corners()
                .fill(theme.overlay_control)
                .child(tab_symbol(tab, theme::MENU_HEADER_ICON, theme)),
        )
        .child(labels)
}

fn navigation(tab: &Tab, theme: &Theme, back: bool) -> El {
    let id = tab.id();
    row()
        .key(format!("{KEY}-navigation"))
        .gap(theme::MENU_NAV_GAP)
        .pb(theme::MENU_NAV_GAP)
        .child(nav_button(
            "Back",
            &icons::BACK,
            back,
            theme,
            act(id, move |s, _| s.browser.go_back(id)),
        ))
        .child(nav_button(
            "Forward",
            &icons::FORWARD,
            tab.can_go_forward,
            theme,
            act(id, move |s, _| s.browser.go_forward(id)),
        ))
        .child(nav_button(
            "Reload",
            &icons::RELOAD,
            true,
            theme,
            act(id, move |s, _| s.browser.reload(id)),
        ))
}

/// One of the header's equal-width buttons. A disabled one keeps its fill and dims its content.
fn nav_button(
    label: &'static str,
    glyph: &'static Icon,
    enabled: bool,
    theme: &Theme,
    press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let owner = format!("{KEY}-nav-{label}");
    let content = if enabled { 1.0 } else { theme.disabled_opacity };
    let glyph_content = icon(glyph, theme::MENU_ICON).color(theme.icon);
    let button = row()
        .key(owner.clone())
        .role("button")
        .label(label)
        .w(theme::MENU_NAV_WIDTH)
        .h(theme::MENU_NAV_HEIGHT)
        .gap(theme::MENU_ICON_GAP)
        .center()
        .radius(theme::MENU_NAV_RADIUS)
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
    let mut menu = context_menu(KEY, el(), Some(*point), crate::ui::window::size(state)[1])
        .native()
        .on_close(|s: &mut AppState| s.dismiss_page_menu());
    if let Some(media) = info.media {
        menu = menu.item(
            item(
                id,
                if media.playing { "Pause" } else { "Play" },
                move |s, _| {
                    s.browser
                        .send(id, ViewCommand::MediaAction(MediaAction::TogglePlay))
                },
            )
            .icon(if media.playing {
                &icons::PAUSE
            } else {
                &icons::RESUME
            }),
        );
        menu = menu.item(item(
            id,
            if media.muted { "Unmute" } else { "Mute" },
            move |s, _| {
                s.browser
                    .send(id, ViewCommand::MediaAction(MediaAction::ToggleMute))
            },
        ));
        if media.can_enter_picture_in_picture || media.in_picture_in_picture {
            let label = if media.in_picture_in_picture {
                "Exit Picture in Picture"
            } else {
                "Picture in Picture"
            };
            menu = menu.item(item(id, label, move |s, _| {
                s.browser.send(
                    id,
                    ViewCommand::MediaAction(MediaAction::TogglePictureInPicture),
                )
            }));
        }
        if !info.url.is_empty() || !info.selection.is_empty() || info.editable {
            menu = menu.separator();
        }
    }
    if !info.url.is_empty() {
        if !info.image {
            menu = menu.item(
                item(id, "Open Link", move |s, _| {
                    s.browser.send(
                        id,
                        ViewCommand::OpenContext {
                            request,
                            new_tab: false,
                        },
                    )
                })
                .icon(&icons::OPEN),
            );
        }
        menu = menu.item(
            item(
                id,
                if info.image {
                    "Open Image in New Tab"
                } else {
                    "Open Link in New Tab"
                },
                move |s, _| {
                    s.browser.send(
                        id,
                        ViewCommand::OpenContext {
                            request,
                            new_tab: true,
                        },
                    )
                },
            )
            .icon(&icons::OPEN_TAB),
        );
        let url = info.url.clone();
        if !info.image && opens_elsewhere(&url) {
            menu = crate::ui::profiles::container_menu(state, menu, Some(tab), &url);
            menu = menu.separator();
            menu = link_destinations(menu, state, id, request, &url);
        }
        // Private windows keep nothing on disk they weren't asked to, and only web addresses
        // download.
        let can_save = !state.browser.private && elaris_core::downloads::web(&url);
        if can_save {
            let save_url = url.clone();
            let profile = tab.site();
            if !info.image && opens_elsewhere(&url) {
                menu = menu.separator();
            }
            menu = menu.item(
                if info.image {
                    item(id, "Save Image As…", move |_, tx| {
                        save_as(
                            "Save Image As",
                            save_url.clone(),
                            profile.clone(),
                            "image",
                            tx,
                        )
                    })
                } else {
                    item(id, "Save Link As…", move |_, tx| {
                        save_as(
                            "Save Link As",
                            save_url.clone(),
                            profile.clone(),
                            "download",
                            tx,
                        )
                    })
                }
                .icon(&icons::DOWNLOAD),
            );
        }
        if info.copyable_image {
            if can_save || !info.image {
                menu = menu.separator();
            }
            menu = menu.item(
                item(id, "Copy Image", move |s, _| {
                    s.browser.send(id, ViewCommand::CopyContextImage(request))
                })
                .icon(&icons::COPY),
            );
        }
        if !info.copyable_image && can_save {
            menu = menu.separator();
        }
        let (label, address) = if info.image {
            ("Copy Image Address", url.clone())
        } else {
            ("Copy Link Address", crate::clean_link::for_copy(&url))
        };
        let cleaned = address != url;
        menu = menu.item(item(id, label, move |_, tx| tx.copy(&address)).icon(&icons::LINK));
        if cleaned {
            menu = menu.item(item(id, "Copy Original Link", move |_, tx| tx.copy(&url)));
        }
    } else if info.media.is_none() {
        menu = with_header(menu, tab, theme, state.browser.can_go_back(tab))
            .separator()
            .item(item(id, "Reload Without Cache", move |s, _| {
                s.browser.reload_bypassing_cache(id)
            }))
            .item(item(id, "View Page Source", move |s, _| {
                s.browser.view_source(id)
            }))
            .separator()
            .item(item(id, "Take Screenshot", move |s, _| {
                s.browser.take_screenshot(id, false)
            }))
            .item(item(id, "Screenshot Full Page", move |s, _| {
                s.browser.take_screenshot(id, true)
            }))
            .separator();
        menu = bookmark_item(menu, state, tab).separator();
        menu = translation_items(menu, tab);
    }
    if !info.selection.is_empty() {
        if info.url.is_empty() && info.media.is_none() {
            menu = menu.separator();
        }
        let text = info.selection.clone();
        menu = menu.item(item(id, "Copy", move |_, tx| tx.copy(&text)).icon(&icons::COPY));
        if !info.url.is_empty()
            && let Some(url) = link_to_highlight(&info.url, &info.selection)
        {
            menu = menu.item(item(id, "Copy Link to Highlight", move |_, tx| {
                tx.copy(&url)
            }));
        }
        if let Some((query, quoted)) = search_text(&info.selection) {
            let engine = state.page_search_label(id);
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
        if info.editable {
            menu = menu.item(item(id, "Cut", move |s, _| {
                s.browser.send(id, ViewCommand::Edit(Edit::Cut))
            }));
        }
    }
    if info.editable {
        if !info.selection.is_empty() {
            menu = menu.separator();
        }
        menu = menu.item(item(id, "Paste", move |_, tx| super::paste(id, false, tx)));
    }
    if info.url.is_empty() {
        if info.editable || !info.selection.is_empty() {
            menu = menu.separator();
        }
        menu = menu.item(item(id, "Select All", move |s, _| {
            s.browser.send(id, ViewCommand::Edit(Edit::SelectAll))
        }));
        if state.is_mini() {
            menu = menu.item(item(id, "Open in Elaris", crate::app::open_in_browser));
        }
        if info.media.is_none() {
            menu = page_style(menu.separator(), state, id);
        }
    }
    menu = extensions::add(menu, id, &info.extensions, native_menus());
    menu.build(state, theme, layer);
}

/// "Page Style", the choice Settings offers under Appearance. Connected tabs need pages edge to
/// edge, so the choices are disabled with them.
pub(crate) fn page_style(menu: Menu, state: &AppState, id: TabId) -> Menu {
    menu.submenu(
        "Page Style",
        PageStyle::ALL.map(|style| {
            item(id, style.label(), move |s, _| s.set_page_style(style))
                .checked(state.page_style() == style)
                .disabled(state.connected_tabs())
        }),
    )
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

/// Where else the link a menu was opened on can open: another window, a private window, split
/// view beside the page, or Peek.
fn link_destinations(menu: Menu, state: &AppState, id: TabId, request: u64, url: &str) -> Menu {
    let private = state.browser.private;
    let window_url = url.to_owned();
    let mut menu = menu.item(item(id, "Open Link in New Window", move |state, tx| {
        state.open_link_window(id, &window_url, private, tx);
    }));
    if !private {
        let private_url = url.to_owned();
        menu = menu.item(item(id, "Open Link in Private Window", move |state, tx| {
            state.open_link_window(id, &private_url, true, tx);
        }));
    }
    let mini_url = url.to_owned();
    menu = menu.item(
        item(id, "Open Link in Mini Window", move |s, _| {
            s.browser.send(id, ViewCommand::PrepareContext(request));
            s.open_mini_link(id, mini_url.clone(), request);
        })
        .hint(if cfg!(target_os = "macos") {
            "⌥⌘Click"
        } else {
            "Ctrl+Alt+Click"
        }),
    );
    let split_url = url.to_owned();
    menu.item(
        item(id, "Open Link in Split View", move |s, tx| {
            s.split_context_link(id, split_url.clone(), request);
            // The link's pane is now the active one.
            tx.focus(crate::ui::viewport::focus_key(&s.browser), false);
        })
        .icon(&icons::SPLIT_VIEW),
    )
    .item(item(id, "Peek Link", move |s, _| {
        let point = s.page_menu.point_in_page;
        s.browser.note_peek_origin(id, point);
        s.browser.send(id, ViewCommand::PeekContext(request));
    }))
}

/// Bookmarks the page, or removes its bookmark, as the tab menu does.
fn bookmark_item(menu: Menu, state: &AppState, tab: &Tab) -> Menu {
    let id = tab.id();
    let bookmarked = state.is_bookmarked(tab).then(|| tab.url.clone());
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
        .icon(glyph),
    )
}
