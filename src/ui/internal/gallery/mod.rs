// SPDX-License-Identifier: GPL-3.0-only

//! A window-local sandbox. No profile, tab or settings writes.

mod controls;
mod preview;
#[cfg(test)]
mod tests;

use super::{PageContext, PageLayout};
use crate::app::AppState;
use crate::ui::{components::widgets, icons, theme};
use elaris_ui::{El, TextEdit, col, row, tok::space};
use elaris_ui_kit::{Button, ButtonVariant, SegmentedControl};

const PALETTES: [&str; 3] = ["Ember", "Lagoon", "Iris"];
const SKIES: [&str; 3] = ["Dawn", "Noon", "Dusk"];
const SCENES: [&str; 3] = ["Coast", "Hills", "Sea"];

pub(crate) struct Gallery {
    title: TextEdit,
    palette: usize,
    sky: usize,
    scene: usize,
    light: f32,
    stars: bool,
    count: usize,
    native: bool,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            title: TextEdit::default(),
            palette: 0,
            sky: 2,
            scene: 0,
            light: 72.0,
            stars: true,
            count: 12,
            native: cfg!(target_os = "macos"),
        }
    }
}

impl Gallery {
    #[cfg(test)]
    pub(crate) fn rune_only() -> Self {
        Self {
            native: false,
            ..Self::default()
        }
    }

    fn reset(state: &mut AppState) {
        state.gallery = Self {
            native: state.gallery.native,
            ..Self::default()
        };
    }

    fn next(state: &mut AppState) {
        let g = &mut state.gallery;
        g.palette = (g.palette + 1) % PALETTES.len();
        g.sky = (g.sky + 1) % SKIES.len();
        g.scene = (g.scene + 1) % SCENES.len();
        g.light = [72.0, 55.0, 85.0][g.palette];
    }

    fn select_palette(&mut self, index: usize) {
        if index < PALETTES.len() {
            self.palette = index;
        }
    }

    fn title(&self) -> &str {
        match self.title.text.trim() {
            "" => ["Afterglow", "Blue hour", "Daydream"][self.palette],
            title => title,
        }
    }

    fn star_count(&self) -> String {
        if self.count == 1 {
            "1 star".to_owned()
        } else {
            format!("{} stars", self.count)
        }
    }
}

fn toolbar(cx: &mut PageContext) -> El {
    let actions = row().center_y().gap(space::S2).child(
        Button::new("Reset")
            .variant(ButtonVariant::Ghost)
            .on_press(Gallery::reset)
            .build(&cx.kit)
            .key("gallery-reset"),
    );
    let mode = cfg!(target_os = "macos").then(|| {
        SegmentedControl::new(
            &["SwiftUI", "Rune"],
            Some(usize::from(!cx.state.gallery.native)),
        )
        .min_width(158.0)
        .label("Control renderer")
        .on_pick(|s: &mut AppState, index, _| s.gallery.native = index == 0)
        .build(&cx.kit)
        .key("gallery-renderer")
    });
    let width = cx.width.min(theme::PAGE_CONTENT_WIDTH) - 2.0 * super::layout::inset(cx);
    let controls = if width < 364.0 {
        col().items_start().gap(space::S2)
    } else {
        row().justify_between().center_y()
    };
    col()
        .w_full()
        .gap(space::S3)
        .child(preview::view(&cx.state.gallery, width, cx.compact))
        .child(
            controls
                .w_full()
                .children(mode)
                .child(actions.child(controls::next(cx))),
        )
}

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    let tools = toolbar(cx);
    let look = controls::appearance(cx);
    let details = controls::details(cx);
    let meters = controls::meters(cx);
    let sections = [
        widgets::section(
            "gallery-appearance",
            &icons::PALETTE,
            "Appearance",
            cx.theme,
            look,
        ),
        widgets::section(
            "gallery-details",
            &icons::IMAGES,
            "Scene details",
            cx.theme,
            details,
        ),
        widgets::section(
            "gallery-meters",
            &icons::ACTIVITY,
            "Indicators",
            cx.theme,
            meters,
        ),
    ];
    let (w, h) = cx.rune.window_size();
    let height = cx
        .state
        .browser
        .displayed_split()
        .map_or(h, |split| split.pane_rect([0.0, 0.0, w, h], cx.side)[3]);
    let content = col().w_full().gap(theme::PAGE_GROUP_GAP);
    let layout = if height < 560.0 {
        PageLayout::new("gallery-scroll", content.child(tools).children(sections))
    } else {
        PageLayout::new("gallery-scroll", content.children(sections)).toolbar(tools)
    };
    let summary = if cfg!(target_os = "macos") {
        "Switch between SwiftUI and Rune to compare controls on the same scene."
    } else {
        "Adjust the scene with Rune controls. On macOS, you can also compare them with SwiftUI."
    };
    layout.description(summary)
}
