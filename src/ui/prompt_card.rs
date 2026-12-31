// SPDX-License-Identifier: GPL-3.0-only

//! The card that page-driven prompts share, anchored to the top-left of the page: permission
//! requests and links that open another application.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Icon, ScrollSpec, col, row, text};

use crate::ui::components::surface;
use crate::ui::components::widgets::block_pointer;
use crate::ui::theme::{self, Theme};

// Leave room for the requesting site beside the icon and the private-session choices below.
const MIN_WIDTH: f32 = 256.0;

/// What leads a card's title.
#[derive(Clone, Copy)]
pub(super) enum Mark {
    None,
    /// A muted glyph beside the title.
    Glyph(&'static Icon),
    /// An accent glyph on a tile, for a request the user is asked to grant.
    Tile(&'static Icon),
}

pub(super) struct PromptCard<'a> {
    key: &'static str,
    label: &'static str,
    mark: Mark,
    title: String,
    detail: Option<String>,
    body: Vec<El>,
    theme: &'a Theme,
    origin: [f32; 2],
}

impl<'a> PromptCard<'a> {
    /// `key` identifies the card between builds and `label` names it for assistive technology;
    /// `origin` is where the page starts.
    pub(super) fn new(
        key: &'static str,
        label: &'static str,
        theme: &'a Theme,
        origin: [f32; 2],
    ) -> Self {
        Self {
            key,
            label,
            mark: Mark::None,
            title: String::new(),
            detail: None,
            body: Vec::new(),
            theme,
            origin,
        }
    }

    pub(super) fn mark(mut self, mark: Mark) -> Self {
        self.mark = mark;
        self
    }

    pub(super) fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// A muted line of explanation under the title.
    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// One row of actions below the explanation.
    pub(super) fn child(mut self, child: El) -> Self {
        self.body.push(child);
        self
    }

    pub(super) fn build(self, state: &crate::app::AppState) -> El {
        // Layout reports arrive a frame later. Remount only the guard so the choices
        // are disabled before the moved card is drawn, without resetting its scroll.
        let guard = elaris_ui::memo::layout(self.key).map(|rect| {
            elaris_ui::el()
                .key(format!("prompt-placement-{rect:?}"))
                .absolute(0.0, 0.0)
                .on_mount(super::permission_prompt::card_placed)
        });
        self.layout(
            super::viewport::pane_right_gap(state),
            super::window::size(state),
        )
        .children(guard)
    }

    fn layout(self, right_gap: f32, [width, height]: [f32; 2]) -> El {
        let theme = self.theme;
        let heading = text(self.title)
            .font(type_::TITLE)
            .color(theme.text)
            .wrap_anywhere();
        // The detail sits under the title, beside the mark, so the mark leads both lines.
        let mut words = col().grow(1.0).min_w(0.0).gap(space::S1).child(heading);
        if let Some(detail) = self.detail {
            words = words.child(
                text(detail)
                    .font(type_::LABEL)
                    .color(theme.text_muted)
                    .wrap_anywhere(),
            );
        }
        let header = row().w_full().gap(space::S3);
        let header = match self.mark {
            Mark::None => header.child(words),
            Mark::Glyph(glyph) => header
                .child(elaris_ui::icon(glyph, theme::ICON).color(theme.text_muted))
                .child(words),
            Mark::Tile(glyph) => header
                .child(
                    col()
                        .center()
                        .w(theme::ICON_TILE)
                        .h(theme::ICON_TILE)
                        .radius(theme::FIND_RADIUS)
                        .fill(theme.overlay_control)
                        .child(elaris_ui::icon(glyph, theme::ICON).color(theme.accent)),
                )
                .child(words),
        };
        // Leave at least one readable line above fixed actions. In a short pane the
        // site and all choices share one viewport, starting at the site.
        let top = self.origin[1] + theme::FIND_INSET;
        let room = height - top - theme::FIND_INSET;
        let actions = self.body.len() as f32 * (theme::ACTION_HEIGHT + space::S1) - space::S1;
        let scroll_all =
            room < 2.0 * theme::PROMPT_PADDING + type_::TITLE.line_px() + space::S3 + actions;
        let body = col().w_full().gap(space::S1).children(self.body);
        let content = col()
            .key("prompt-content")
            .w_full()
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(header);
        let card = surface::popover(
            block_pointer(col()),
            theme::FIND_RADIUS,
            theme.overlay_panel,
            theme,
        )
        .key(self.key)
        .w_full()
        .max_w(theme::FIND_WIDTH)
        .shrink()
        .min_h(0.0)
        .px(theme::PROMPT_PADDING)
        .gap(space::S3)
        .role("group")
        .label(self.label);
        let card = if scroll_all {
            card.py(space::S2).child(content.gap(space::S3).child(body))
        } else {
            card.py(theme::PROMPT_PADDING).child(content).child(body)
        };
        // Slide left before crossing the pane's right edge, which may border a dock.
        let slack = (width - MIN_WIDTH).max(0.0);
        let right = (right_gap + theme::FIND_INSET).min(slack);
        let left = (self.origin[0] + theme::FIND_INSET).min(slack - right);
        // In the last of several stacked panes, move up only enough for one choice.
        let latest = height - theme::FIND_INSET - theme::ACTION_HEIGHT - 2.0 * space::S2;
        col()
            .pin(
                Some(left),
                Some(top.min(latest)),
                Some(right),
                Some(theme::FIND_INSET),
            )
            .items_start()
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_ui::{Env, Runtime, el};

    #[test]
    fn card_contains_its_children() {
        let mut rt = Runtime::new(
            (),
            |_: &(), _| {
                let theme = theme::for_settings(&Default::default(), true);
                let theme: &'static Theme = Box::leak(Box::new(theme));
                let card = PromptCard::new("card", "Card", theme, [0.0, 0.0])
                    .mark(Mark::Tile(&crate::ui::icons::PASSKEY))
                    .title("Sign in to www.passkeys.io")
                    .detail("Scan this code with your phone's camera, or connect your security key and touch it.")
                    .child(el().key("qr").w(184.0).h(184.0))
                    .child(el().key("btn").w_full().h(28.0))
                    .layout(0.0, [800.0, 600.0]);
                el().child(card)
            },
            (800.0, 600.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let card = rt.presented("card").unwrap().0;
        let qr = rt.presented("qr").unwrap().0;
        let btn = rt.presented("btn").unwrap().0;
        assert!(qr[1] + qr[3] <= card[1] + card[3]);
        assert!(btn[1] + btn[3] <= card[1] + card[3]);
        assert!(qr[0] + qr[2] <= card[0] + card[2]);
    }

    #[test]
    fn card_takes_clicks_instead_of_the_page_behind_it() {
        use elaris_ui::Pick;
        let mut rt = Runtime::new(
            (),
            |_: &(), _| {
                let theme = theme::for_settings(&Default::default(), true);
                let theme: &'static Theme = Box::leak(Box::new(theme));
                let card = PromptCard::new("card", "Card", theme, [0.0, 0.0])
                    .title("Allow notifications?")
                    .layout(0.0, [800.0, 600.0]);
                el().child(el().key("page").w_full().h_full().on_press(|_: &mut ()| {}))
                    .child(card)
            },
            (800.0, 600.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let [x, y, w, h] = rt.presented("card").unwrap().0;
        let picked = rt
            .element_at_with(x + w - 2.0, y + h - 2.0, Pick::new().interactive(true))
            .and_then(|picked| picked.key().map(str::to_owned));
        assert_eq!(picked.as_deref(), Some("card"));
    }
}
