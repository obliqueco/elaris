// SPDX-License-Identifier: GPL-3.0-only

//! The About page's "Your Passport" section: the card beside its details and actions.

use elaris_core::passport::card::Card;
use elaris_ui::tok::{space, type_};
use elaris_ui::{Cycle, El, Transition, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use super::{MATCHED_CARD, card, editor, light, share};
use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::theme::{self, Theme};

const CARD_WIDTH: f32 = 232.0;

/// The About page's "Your Passport" section, and the dialogs it opens.
pub(crate) fn section(cx: &mut PageContext) -> El {
    if !cx.state.passport_ready() {
        return section_surface(cx.theme, loading(cx));
    }
    let card = cx.state.passport_card();
    if card::artwork_pending(&card) {
        return section_surface(cx.theme, loading(cx));
    }
    let fresh = if cx.reduced_motion {
        Vec::new()
    } else {
        cx.state.fresh_stamps()
    };
    if cx.state.passport.sharing {
        share::dialog(cx, &card, &fresh);
    }
    if let Some(preview) = cx.state.passport_preview() {
        editor::dialog(cx, &preview);
    }

    let preview = preview(cx, &card, &fresh);
    let side = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(theme::PAGE_ROW_GAP)
        .child(details(cx.theme, &card))
        .child(el().grow(1.0))
        .children(notice(cx))
        .child(actions(cx));
    let content = if cx.compact {
        col()
            .w_full()
            .items_center()
            .gap(theme::PAGE_SECTION_GAP)
            .child(preview)
            .child(side.w_full())
    } else {
        row()
            .w_full()
            .gap(theme::PAGE_SECTION_GAP)
            .child(preview)
            .child(side.h(CARD_WIDTH * card::ASPECT))
    };
    section_surface(cx.theme, content)
}

fn section_surface(theme: &Theme, content: El) -> El {
    widgets::section(
        "settings-section-Your Passport",
        "Your Passport",
        theme,
        widgets::surface(theme)
            .padding(theme::PAGE_GROUP_PADDING)
            .child(content),
    )
}

/// Reserve the card's space and give the inline loader a soft accent pulse.
fn loading(cx: &PageContext) -> El {
    let corner = card::corner(CARD_WIDTH);
    let mut glow = el()
        .key("passport-loading-glow")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(corner)
        .fill(cx.theme.accent.alpha(0.12))
        .a11y_hidden();
    if !cx.reduced_motion {
        glow = glow.cycle(Cycle {
            period: 1.4,
            phase: 0.0,
            stops: &[(0.0, 0.28), (0.5, 1.0), (1.0, 0.28)],
            still: 0.28,
            fps: 24.0,
        });
    }
    let mut placeholder = col()
        .key("passport-loading")
        .size(CARD_WIDTH, CARD_WIDTH * card::ASPECT)
        .center()
        .radius(corner)
        .fill(cx.theme.accent.alpha(0.06))
        .border(1.0, cx.theme.accent.alpha(0.2))
        .role("status")
        .child(glow)
        .child(
            text("Loading Passport…")
                .font(type_::BODY)
                .color(cx.theme.text_muted),
        );
    if !cx.reduced_motion {
        placeholder = placeholder.transition(Transition::opacity());
    }
    if cx.compact {
        col().w_full().items_center().child(placeholder)
    } else {
        placeholder
    }
}

/// The card, or the space it leaves while the share dialog's card stands in for it.
fn preview(cx: &PageContext, card: &Card, fresh: &[&'static str]) -> El {
    // As the Share button, which waits for an image being made.
    let share: fn(&mut AppState) = |state| {
        if !state.passport.exporting() {
            state.open_passport_share();
        }
    };
    if cx.reduced_motion {
        return card::card(card, CARD_WIDTH, fresh)
            .cursor(elaris_ui::Cursor::Pointer)
            .on_press(share);
    }
    if cx.state.passport.sharing {
        return el().size(CARD_WIDTH, CARD_WIDTH * card::ASPECT);
    }
    light::lit(
        &cx.state.passport.light,
        card::card(card, CARD_WIDTH, fresh),
        CARD_WIDTH,
    )
    .on_press(share)
    .matched(MATCHED_CARD)
}

/// What the card records, as label and value rows divided by hairlines.
fn details(theme: &Theme, card: &Card) -> El {
    let appearance = &card.appearance;
    let stamps = match card.stamps.len() {
        0 => "None yet".to_owned(),
        1 => "1 stamp".to_owned(),
        count => format!("{count} stamps"),
    };
    let rows = [
        ("Name", card.name.clone()),
        ("Edition", card.edition.clone()),
        ("Member since", card.joined.long()),
        ("Stamps", stamps),
        (
            "Style",
            format!(
                "{} · {}",
                appearance.palette.label(),
                appearance.artwork.label()
            ),
        ),
    ];
    let mut list = col().w_full();
    for (index, (label, value)) in rows.into_iter().enumerate() {
        if index > 0 {
            list = list.child(widgets::separator(theme).px(0.0));
        }
        list = list.child(
            row()
                .w_full()
                .py(space::S2)
                .gap(space::S3)
                .center_y()
                .child(text(label).font(type_::BODY).color(theme.text_muted))
                .child(el().grow(1.0))
                .child(
                    text(value)
                        .font(theme::PAGE_ROW_TITLE)
                        .color(theme.text)
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    list
}

/// Why the Passport can't be changed here, when it can't.
fn notice(cx: &PageContext) -> Option<El> {
    if cx.state.passport_editable() {
        return None;
    }
    let copy = if cx.state.browser.private {
        "Your Passport can't be changed in a private window."
    } else {
        "This Passport was saved by a newer version of Elaris, so it can't be changed here."
    };
    Some(
        text(copy)
            .font(type_::BODY)
            .color(cx.theme.text_muted)
            .wrap(),
    )
}

fn actions(cx: &PageContext) -> El {
    widgets::actions([
        Button::new("Edit Passport")
            .variant(ButtonVariant::Neutral)
            .disabled(!cx.state.passport_editable())
            .on_press(AppState::open_passport_editor)
            .build(&cx.kit)
            .key("passport-edit"),
        Button::new("Share Passport")
            .variant(ButtonVariant::Submit)
            .disabled(cx.state.passport.exporting())
            .on_press(AppState::open_passport_share)
            .build(&cx.kit)
            .key("passport-share"),
    ])
}
