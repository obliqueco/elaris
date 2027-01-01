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
pub(super) fn with_audio(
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

/// [`with_audio`] at the start of a row, with the title as close to the speaker's button as the icon is.
pub(in crate::ui) fn row_leading(
    leading: El,
    speaker: Option<Speaker>,
    id: TabId,
    active: bool,
    theme: &Theme,
) -> El {
    let leading = with_audio(leading, speaker, id, active, theme);
    if speaker.is_some() {
        leading.mr(theme::AUDIO_GAP - theme::ROW_GAP)
    } else {
        leading
    }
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
