// SPDX-License-Identifier: GPL-3.0-only

//! The leading mark: favicon, page glyph, spinner, or a sleep indicator. Sleeping tabs use a
//! greyscale favicon when available; favourites always keep theirs in colour. The speaker button
//! sits beside the mark.

use std::hash::{Hash, Hasher};

use elaris_ui::{El, Icon, Pixels, el, icon, row};

use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::components::controls::icon_button_frame;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

/// What hovering a sleeping tab says.
const SLEEP_HINT: &str = "Hibernated, click to wake";

/// What a tab's leading mark shows.
pub(super) enum Mark<'a> {
    Picture(&'a Pixels),
    /// A sleeping tab's favicon, grey and faded.
    Faded(&'a Pixels),
    Sleeping,
    Loading {
        spins: bool,
    },
    Page(&'static Icon),
}

impl<'a> Mark<'a> {
    pub(super) fn of(state: &AppState, tab: &'a Tab) -> Self {
        if looks_asleep(tab) {
            return tab.sleeping_favicon().map_or(Self::Sleeping, Self::Faded);
        }
        if tab.loading {
            let spins = !state.reduced_motion();
            return Self::Loading { spins };
        }
        match &tab.favicon {
            Some(favicon) => Self::Picture(favicon),
            None => Self::Page(crate::ui::internal::page_icon(tab.internal.as_ref())),
        }
    }

    pub(super) fn show(&self, active: bool, size: f32, theme: &Theme) -> El {
        let glyph = |glyph| icon(glyph, size).color(ink(active, theme));
        match *self {
            Self::Picture(favicon) => el().size(size, size).center().pixels(favicon),
            Self::Faded(favicon) => el()
                .size(size, size)
                .center()
                .pixels(favicon)
                .opacity(theme::ASLEEP_ICON_OPACITY),
            Self::Sleeping => glyph(&icons::BED).label("Hibernated"),
            Self::Loading { spins } => {
                let mark = glyph(&icons::LOADING).label("Loading");
                if spins {
                    mark.looping(elaris_ui::LoopSpec::rotation(theme::LOADING_PERIOD))
                } else {
                    mark
                }
            }
            Self::Page(page) => glyph(page),
        }
    }
}

/// Two marks hash alike when they show the same: a picture is told by its handle, and a glyph by
/// its address.
impl Hash for Mark<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match *self {
            Self::Picture(favicon) | Self::Faded(favicon) => favicon.signature().hash(state),
            Self::Sleeping => {}
            Self::Loading { spins } => spins.hash(state),
            Self::Page(glyph) => std::ptr::hash(glyph, state),
        }
    }
}

fn ink(active: bool, theme: &Theme) -> elaris_ui::Color {
    if active { theme.text } else { theme.text_muted }
}

pub(in crate::ui) fn tab_icon(
    state: &AppState,
    tab: &Tab,
    active: bool,
    size: f32,
    theme: &Theme,
) -> El {
    Mark::of(state, tab).show(active, size, theme)
}

/// The speaker button of a tab that plays sound or is muted.
#[derive(Clone, Copy, Hash)]
pub(in crate::ui) enum Speaker {
    Playing,
    Muted,
}

impl Speaker {
    pub(in crate::ui) fn of(tab: &Tab) -> Option<Self> {
        if tab.muted {
            Some(Self::Muted)
        } else {
            tab.playing_audio.then_some(Self::Playing)
        }
    }

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Muted => "Unmute tab",
            Self::Playing => "Mute tab",
        }
    }

    pub(in crate::ui) fn glyph(self) -> &'static Icon {
        match self {
            Self::Muted => &icons::MUTED,
            Self::Playing => &icons::AUTOPLAY,
        }
    }

    /// Pressing it mutes or unmutes tab `id`.
    fn button(self, id: TabId, active: bool, theme: &Theme) -> El {
        icon_button_frame(
            &format!("audio-{}", id.raw()),
            self.label(),
            theme::AUDIO_BUTTON,
            theme,
        )
        .hover(theme.hover)
        .child(icon(self.glyph(), theme::AUDIO_ICON).color(ink(active, theme)))
        .on_press(move |state: &mut AppState| state.browser.toggle_muted(id))
    }
}

/// `leading`, followed by the button of tab `id`'s `speaker`.
pub(in crate::ui) fn with_audio(
    leading: El,
    speaker: Option<Speaker>,
    id: TabId,
    active: bool,
    theme: &Theme,
) -> El {
    let Some(speaker) = speaker else {
        return leading;
    };
    row()
        .center_y()
        .gap(theme::AUDIO_GAP)
        .child(leading)
        .child(speaker.button(id, active, theme))
}

/// Fades a sleeping tab, so the tabs still holding memory stand out.
pub(in crate::ui) fn dim_if_asleep(element: El, tab: &Tab) -> El {
    if looks_asleep(tab) {
        element.opacity(theme::ASLEEP_OPACITY)
    } else {
        element
    }
}

/// Help uses control characters to separate rows and keycaps. Keep the wake hint in view.
fn hint_title(title: &str) -> String {
    const TITLE_CHARS: usize = 64;
    let mut chars = title
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'));
    let mut title: String = chars.by_ref().take(TITLE_CHARS).collect();
    if chars.next().is_some() {
        title.push('…');
    }
    title
}

/// Says that a sleeping tab hibernates: aloud, and in a tooltip where a click wakes it. A sleeping
/// tab has no hover preview, so one that shows no title passes it as `untitled` to start the tooltip.
pub(in crate::ui) fn hint_if_asleep(
    element: El,
    asleep: bool,
    show_hint: bool,
    untitled: Option<&str>,
) -> El {
    if !asleep {
        return element;
    }
    let element = element.description_static("Hibernated");
    if !show_hint {
        element
    } else if let Some(title) = untitled {
        element.help(hint_title(title)).help_row(SLEEP_HINT)
    } else {
        element.help(SLEEP_HINT)
    }
}

/// A tile's fill, fainter behind a sleeping tab. It is the only part of a favourite that fades.
pub(in crate::ui) fn tile_fill(asleep: bool, theme: &Theme) -> elaris_ui::Color {
    let fill = theme.address_field;
    if asleep {
        fill.alpha(fill.a * theme::ASLEEP_FILL)
    } else {
        fill
    }
}

/// The fill of a favourite split that is off screen, fainter once all its `panes` sleep.
pub(in crate::ui) fn favourite_split_fill(
    state: &AppState,
    panes: &[TabId],
    theme: &Theme,
) -> elaris_ui::Color {
    let asleep = |id: &TabId| state.browser.tab(*id).is_some_and(|tab| tab.asleep);
    tile_fill(panes.iter().all(asleep), theme)
}

/// Whether the tab's icon and title fade while it sleeps. A favourite's never do: people find
/// them by their icons.
pub(super) fn looks_asleep(tab: &Tab) -> bool {
    tab.asleep && tab.section() != TabSection::Favourite
}

#[cfg(test)]
mod tests {
    use elaris_ui::{Env, Runtime};

    use super::*;
    use crate::engine::TabUpdate;

    fn favicon() -> TabUpdate {
        TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
            width: 1,
            height: 1,
            rgba: vec![255, 0, 0, 255],
        }))
    }

    #[test]
    fn favourites_keep_their_favicon_at_full_strength_while_asleep_or_unloaded() {
        let mut state = AppState::new(Some("https://active.example/"));
        let [awake, asleep, unloaded, regular] = [
            "https://awake.example/",
            "https://asleep.example/",
            "https://unloaded.example/",
            "https://regular.example/",
        ]
        .map(|url| state.browser.open_tab(url).unwrap());
        for (index, tab) in [asleep, unloaded, awake].into_iter().enumerate() {
            state
                .browser
                .move_tab_to(tab, TabSection::Favourite, index)
                .unwrap();
        }
        // Pinned before its favicon arrived, so its pinned page saved none.
        state.browser.tab_mut(unloaded).unwrap().update(favicon());
        state.browser.reset_to_pinned_page(unloaded, true).unwrap();
        for tab in [asleep, regular] {
            let tab = state.browser.tab_mut(tab).unwrap();
            tab.update(favicon());
            tab.asleep = true;
        }
        for tab in [asleep, unloaded] {
            let tab = state.browser.tab(tab).unwrap();
            assert!(tab.asleep && tab.favicon.is_some());
            assert!(!looks_asleep(tab));
        }
        assert!(looks_asleep(state.browser.tab(regular).unwrap()));

        let mut runtime = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::default());
        runtime.set_system_reduced_motion(true);
        runtime.frame(0.0);
        runtime.frame(0.5);
        for tab in [asleep, unloaded] {
            let (_, opacity) = runtime
                .presented(&format!("favourite-{}", tab.raw()))
                .unwrap();
            assert_eq!(opacity, 1.0);
            let icon = runtime
                .elements()
                .into_iter()
                .find(|element| element.key == Some(format!("favourite-icon-{}", tab.raw())))
                .unwrap();
            assert_ne!(icon.label.as_deref(), Some("Hibernated"));
        }
        let fill = |tab: TabId| {
            let key = format!("favourite-{}", tab.raw());
            let elements = runtime.elements();
            let tile = elements.iter().find(|e| e.key.as_deref() == Some(&key));
            tile.unwrap().fill.a
        };
        assert!(fill(asleep) < fill(awake), "only the tile behind it fades");
        let (_, opacity) = runtime
            .presented(&format!("tab-{}", regular.raw()))
            .unwrap();
        assert_eq!(opacity, theme::ASLEEP_OPACITY);
    }

    /// Rests the pointer on `key` and returns the tooltip that shows.
    fn tooltip(window: &mut Runtime<AppState>, key: &str) -> Option<String> {
        window.pointer_leave();
        window.frame(1.0);
        let ([x, y, w, h], _) = window.presented(key).unwrap();
        window.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..150 {
            window.frame(1.0 / 60.0);
        }
        window.help_tooltip().map(|(text, _)| text.to_owned())
    }

    #[test]
    fn sleeping_tiles_keep_one_bounded_title_above_the_wake_hint() {
        let mut state = AppState::new(Some("https://active.example/"));
        let active = state.browser.active_tab().unwrap().id();
        let id = state.browser.open_tab("https://tile.example/").unwrap();
        state
            .browser
            .move_tab_to(id, TabSection::Favourite, 0)
            .unwrap();
        state.browser.activate_tab(active);
        let tab = state.browser.tab_mut(id).unwrap();
        tab.asleep = true;
        tab.title = format!("a\u{1e}b\u{1f}c\n\u{2028}{}", "界".repeat(1000));
        let mut window = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::default());
        window.set_system_reduced_motion(true);
        window.frame(0.0);
        let key = format!("favourite-{}", id.raw());
        let expected = format!("abc{}…\n{SLEEP_HINT}", "界".repeat(61));
        assert_eq!(tooltip(&mut window, &key), Some(expected));

        window.update(|state, _| state.browser.tab_mut(id).unwrap().title = "\u{1f}\u{1e}".into());
        assert_eq!(tooltip(&mut window, &key).as_deref(), Some(SLEEP_HINT));
    }

    #[test]
    fn hovering_a_sleeping_tab_says_a_click_wakes_it_in_every_layout() {
        for horizontal in [false, true] {
            let mut state = AppState::new(Some("https://active.example/"));
            let active = state.browser.active_tab().unwrap().id();
            let [regular, pinned, favourite, awake] = ["regular", "pinned", "favourite", "awake"]
                .map(|name| {
                    let url = format!("https://{name}.example/");
                    let id = state.browser.open_tab(&url).unwrap();
                    state.browser.tab_mut(id).unwrap().title = name.into();
                    id
                });
            for (tab, section) in [
                (pinned, TabSection::Pinned),
                (favourite, TabSection::Favourite),
            ] {
                state.browser.move_tab_to(tab, section, 0).unwrap();
            }
            for tab in [active, regular, pinned, favourite] {
                state.browser.tab_mut(tab).unwrap().asleep = true;
            }
            state.browser.activate_tab(active);
            state.browser.tab_mut(active).unwrap().asleep = true;
            if horizontal {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            }
            let mut window = Runtime::new(state, crate::ui::view, (1200.0, 640.0), Env::default());
            window.set_system_reduced_motion(true);
            window.frame(0.0);
            window.frame(0.5);
            for (tab, expected) in [
                (regular, Some("Hibernated, click to wake")),
                (pinned, Some("Hibernated, click to wake")),
                (favourite, Some("favourite\nHibernated, click to wake")),
                (awake, None),
                (active, None),
            ] {
                let section = window.state.browser.tab(tab).unwrap().section();
                let key = super::super::tab_key(&window.state, tab, section);
                let shown = tooltip(&mut window, &key);
                assert_eq!(
                    shown.as_deref(),
                    expected,
                    "{key}, horizontal: {horizontal}"
                );
                let element = window
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some(&key))
                    .unwrap();
                let spoken = (tab != awake).then_some("Hibernated");
                assert_eq!(element.description.as_deref(), spoken, "{key}");
            }
            if !horizontal {
                window.update(|state, _| state.set_pinned_tabs_grid(true));
                window.frame(0.5);
            }
            for id in [regular, pinned, favourite] {
                check_rename_hint(&mut window, id);
            }
        }
    }

    fn check_rename_hint(window: &mut Runtime<AppState>, id: TabId) {
        let section = window.state.browser.tab(id).unwrap().section();
        let key = super::super::tab_key(&window.state, id, section);
        let tab = |window: &Runtime<AppState>| {
            window
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(&key))
                .unwrap()
        };
        window.update(|state, tx| state.start_tab_rename(id, tx));
        window.frame(0.5);
        assert_eq!(window.state.renaming_tab, Some(id));
        let editing = tab(window);
        assert_eq!(editing.help, None, "{key}");
        assert_eq!(editing.description.as_deref(), Some("Hibernated"), "{key}");

        window.update(|state, _| state.cancel_tab_rename());
        window.frame(0.5);
        let restored = tab(window).help;
        assert!(
            restored.is_some_and(|hint| hint.ends_with(SLEEP_HINT)),
            "{key}"
        );
    }

    #[test]
    fn a_favourite_split_fades_once_all_its_panes_sleep() {
        for horizontal in [false, true] {
            let mut state = AppState::new(Some("https://active.example/"));
            let active = state.browser.active_tab().unwrap().id();
            let panes = ["https://left.example/", "https://right.example/"]
                .map(|url| state.browser.open_tab(url).unwrap());
            for (index, tab) in panes.into_iter().enumerate() {
                state
                    .browser
                    .move_tab_to(tab, TabSection::Favourite, index)
                    .unwrap();
            }
            state.browser.activate_tab(panes[0]);
            state.browser.place_split(panes[1], 1);
            state.browser.activate_tab(active);
            if horizontal {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            }
            let split = crate::ui::split_tabs::group_key(panes[0]);
            let mut window = Runtime::new(state, crate::ui::view, (1200.0, 640.0), Env::default());
            window.set_system_reduced_motion(true);
            let mut fill = |asleep: usize| {
                window.update(|state, _| {
                    for (index, tab) in panes.into_iter().enumerate() {
                        state.browser.tab_mut(tab).unwrap().asleep = index < asleep;
                    }
                });
                window.frame(0.5);
                window.frame(0.5);
                let elements = window.elements();
                let group = elements.iter().find(|e| e.key.as_deref() == Some(&split));
                group.unwrap().fill.a
            };
            let awake = fill(0);
            assert_eq!(fill(1), awake, "one pane awake, horizontal: {horizontal}");
            assert!(fill(2) < awake, "horizontal: {horizontal}");
            check_rename_hint(&mut window, panes[0]);

            let sibling = super::super::tab_key(&window.state, panes[1], TabSection::Favourite);
            window.update(|state, tx| state.start_tab_rename(panes[0], tx));
            window.frame(0.5);
            assert_eq!(tooltip(&mut window, &sibling), None);
            assert!(window.find("tab-name-card").is_some());
            let pane = window
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(&sibling))
                .unwrap();
            assert_eq!(pane.description.as_deref(), Some("Hibernated"));
            window.update(|state, _| state.cancel_tab_rename());
            let restored = tooltip(&mut window, &sibling);
            assert!(restored.is_some_and(|hint| hint.ends_with(SLEEP_HINT)));
        }
    }

    #[test]
    fn a_sleeping_tab_is_composited_apart_only_under_the_pointer() {
        let mut state = AppState::new(Some("https://active.example/"));
        let active = state.browser.active_tab().unwrap().id();
        let tabs = (0..8)
            .map(|index| {
                let id = state
                    .browser
                    .open_tab(&format!("https://site-{index}.example/"))
                    .unwrap();
                let tab = state.browser.tab_mut(id).unwrap();
                tab.update(favicon());
                // Some titles fit their row and some are cut.
                tab.update(TabUpdate::Title(
                    "Weekly planning ".repeat(1 + index % 2 * 6),
                ));
                id
            })
            .collect::<Vec<_>>();
        state.browser.activate_tab(active);
        let mut window = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::new(true, 2.0));
        window.set_system_reduced_motion(true);
        let layers = |window: &mut Runtime<AppState>| {
            for _ in 0..30 {
                window.frame(1.0 / 60.0);
            }
            window
                .instances
                .iter()
                .filter(|draw| draw.kind() == Some(elaris_ui::render::Kind::Layer))
                .count()
        };
        let awake = layers(&mut window);
        window.update(|state, _| {
            for &tab in &tabs {
                state.browser.tab_mut(tab).unwrap().asleep = true;
            }
        });
        assert_eq!(layers(&mut window), awake, "sleeping tabs at rest");
        for tab in &tabs {
            let ([x, y, w, h], opacity) = window.presented(&format!("tab-{}", tab.raw())).unwrap();
            assert_eq!(opacity, theme::ASLEEP_OPACITY);
            window.pointer_move(x + w / 2.0, y + h / 2.0);
            assert_eq!(layers(&mut window), awake + 1, "only the row with a fill");
        }
        window.pointer_leave();
        assert_eq!(layers(&mut window), awake);
    }
}
