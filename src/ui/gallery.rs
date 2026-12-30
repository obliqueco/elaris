// SPDX-License-Identifier: GPL-3.0-only

//! Component gallery: the real browser controls on one sheet, without browser chrome or the web engine.
//!
//! Built into debug builds and tests only. Open it with `./elaris run --ui --gallery` (add `./elaris hot` for live
//! edits), then hover, press and Tab through the controls to see their states. `./elaris shots` captures it in light
//! and dark at three sizes, plus hover and keyboard-focus states, for comparison.
//!
//! The "Dark theme" switch flips the sheet between light and dark without leaving the app; it starts on the system's
//! appearance. Toast buttons show the toast stack.
//!
//! Add a component by writing a function that returns a [`section`] and listing it in [`view`]. Take every colour,
//! size and font from `theme` and the kit, as the browser's own pages do.
use crate::app::AppState;
use crate::toast::Toast;
use crate::ui::{
    components::{controls, widgets},
    icons, theme,
};
use elaris_ui::{Cx, El, ScrollSpec, col, icon, row, text};
use elaris_ui_kit::{Button, ButtonVariant};
use std::cell::Cell;

pub(crate) const SEARCH: &str = "gallery-search";
/// Keys of controls a capture can hover or focus to show those states.
pub(crate) const PRIMARY_BUTTON: &str = "gallery-save";
pub(crate) const SECONDARY_BUTTON: &str = "gallery-cancel";
/// Key of the switch that flips the sheet's appearance.
pub(crate) const THEME_SWITCH: &str = "gallery-theme";
/// Keys of the buttons that show toasts.
pub(crate) const TOAST_PLAIN: &str = "gallery-toast";
pub(crate) const TOAST_DETAIL: &str = "gallery-toast-detail";

thread_local! {
    /// The appearance picked with the theme switch; `None` follows the system.
    static DARK: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether this process was asked to show the gallery instead of the browser.
#[cfg(debug_assertions)]
pub(crate) fn requested() -> bool {
    static REQUESTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REQUESTED.get_or_init(|| std::env::var_os("ELARIS_GALLERY").is_some_and(|value| value != "0"))
}

pub(crate) fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    if state.settings.reduce_motion {
        cx.reduced_motion(true);
    }
    theme::follow_system(state, cx);
    let dark = DARK.get().unwrap_or_else(|| cx.system_dark());
    let t = &theme::for_settings(&state.settings, dark);
    // Narrow windows stack each row's control under its label, as the settings pages do.
    let compact = cx.window_size().0 < theme::PAGE_CONTENT_WIDTH;
    let sheet = col()
        .w_full()
        .max_w(theme::PAGE_CONTENT_WIDTH)
        .padding(theme::PAGE_SECTION_GAP)
        .gap(theme::PAGE_SECTION_GAP)
        .child(
            text("Browser controls")
                .font(theme::PAGE_TITLE)
                .color(t.text)
                .role("heading"),
        )
        .child(appearance(state, t, compact, dark))
        .child(search(state, t))
        .child(buttons(t, compact))
        .child(switches(t, compact))
        .child(selection(t))
        .child(long_content(t))
        .child(feedback(t, compact))
        .child(internal_pages(t))
        .child(widgets::message(
            &icons::DOWNLOAD,
            "No downloads yet",
            "Files you download appear here.",
            t,
        ));
    let page = row()
        .w_full()
        .h_full()
        .justify_center()
        .fill(t.internal_page.alpha(1.0))
        .child(
            col()
                .key("gallery-scroll")
                .w_full()
                .max_w(theme::PAGE_CONTENT_WIDTH)
                .h_full()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(sheet),
        );
    let toasts = crate::ui::toast::view(state, t, cx.window_size().0, cx.is_reduced_motion());
    elaris_ui_kit::root(page, toasts)
}

/// A page section holding labelled rows, so every state of one control sits together.
fn section(key: &str, title: &str, t: &theme::Theme, rows: impl IntoIterator<Item = El>) -> El {
    widgets::section(key, &icons::SLIDERS, title, t, widgets::rows(t, rows))
}

/// A row with a caption on the left and the control in a given state on the right, stacked when `compact`.
fn state_row(t: &theme::Theme, compact: bool, caption: &str, control: El) -> El {
    let layout = if compact {
        col().gap(theme::PAGE_ROW_GAP)
    } else {
        row().center_y().justify_between()
    };
    layout
        .w_full()
        .child(text(caption).color(t.text_muted))
        .child(control)
}

fn appearance(state: &AppState, t: &theme::Theme, compact: bool, dark: bool) -> El {
    let kit = t.kit(t.settings_surface);
    let switch = state
        .switch_drag
        .switch(
            &kit,
            THEME_SWITCH,
            "Dark theme",
            dark,
            true,
            move |_: &mut AppState, _| DARK.set(Some(!dark)),
        )
        .key(THEME_SWITCH);
    section(
        "gallery-appearance",
        "Appearance",
        t,
        [state_row(t, compact, "Dark theme", switch)],
    )
}

fn feedback(t: &theme::Theme, compact: bool) -> El {
    let kit = t.kit(t.settings_surface);
    let plain = Button::new("Show toast")
        .build(&kit)
        .key(TOAST_PLAIN)
        .on_press_tx(|state: &mut AppState, tx| state.toasts.show(tx, "Link copied"));
    let rich = Button::new("With detail and Undo")
        .build(&kit)
        .key(TOAST_DETAIL)
        .on_press_tx(|state: &mut AppState, tx| {
            let toast = Toast::new("Closed 3 tabs")
                .icon(&icons::HISTORY)
                .detail("https://example.com/an/address/long/enough/to/truncate/in/the/toast")
                .action("Undo", |_, _| {});
            state.toasts.show(tx, toast);
        });
    section(
        "gallery-feedback",
        "Feedback",
        t,
        [
            state_row(t, compact, "Toast", plain),
            state_row(t, compact, "Toast with detail and action", rich),
        ],
    )
}

/// What a browser page is made of: header, grouped list under a heading, and the states a list
/// shows instead of rows. Every internal page composes these same parts.
fn internal_pages(t: &theme::Theme) -> El {
    let kit = t.kit(t.settings_surface);
    let sample_row = |key: &str, title: &str, detail: &str| {
        row()
            .key(key.to_owned())
            .w_full()
            .min_h(theme::PAGE_ROW_MIN_HEIGHT)
            .px(theme::PAGE_GROUP_PADDING)
            .gap(theme::PAGE_ROW_GAP)
            .center_y()
            .role("listitem")
            .label(format!("{title}, {detail}"))
            .child(icon(&icons::PAGE, theme::ICON).color(t.icon).a11y_hidden())
            .child(
                text(title.to_owned())
                    .font(elaris_ui::tok::type_::BODY)
                    .color(t.text)
                    .single_line()
                    .truncate()
                    .shrink(),
            )
            .child(
                text(detail.to_owned())
                    .font(elaris_ui::tok::type_::BODY)
                    .color(t.text_muted)
                    .single_line()
                    .truncate()
                    .shrink(),
            )
    };
    let list = widgets::section(
        "gallery-page-list",
        &icons::HISTORY,
        "Today",
        t,
        widgets::group(t).role("list").label("Today").children([
            sample_row(
                "gallery-row-1",
                "The Rust Programming Language",
                "doc.rust-lang.org",
            ),
            sample_row("gallery-row-2", "Ladybird Browser", "ladybird.org"),
            sample_row(
                "gallery-row-3",
                "A long page title that is cut short rather than wrapping",
                "example.com",
            ),
        ]),
    );
    let retry = Button::new("Try Again")
        .variant(ButtonVariant::Ghost)
        .build(&kit)
        .key("gallery-page-retry");
    let states = [
        ("Loading", widgets::loading("Loading history…", t)),
        (
            "Empty",
            widgets::message(
                &icons::HISTORY,
                "No browsing history yet",
                "Pages you visit will appear here.",
                t,
            ),
        ),
        (
            "Error",
            widgets::message(
                &icons::INFO,
                "History unavailable",
                "The database could not be read.",
                t,
            )
            .child(retry),
        ),
    ];
    // Each part sits under its caption on the page surface, as it does on a real page, rather than
    // inside the grouped rows the other sections use.
    let part = |caption: &str, sample: El| {
        col()
            .w_full()
            .gap(theme::PAGE_SECTION_TITLE_GAP)
            .child(
                text(caption.to_owned())
                    .font(elaris_ui::tok::type_::LABEL)
                    .color(t.text_muted)
                    .px(theme::PAGE_GROUP_PADDING),
            )
            .child(sample)
    };
    let header = crate::ui::internal::layout::header(
        "History",
        Some("Your latest visit to each address, newest first."),
        t,
        false,
    );
    widgets::section(
        "gallery-internal-pages",
        &icons::PAGE,
        "Internal pages",
        t,
        col()
            .w_full()
            .gap(theme::PAGE_SECTION_GAP)
            .child(part("Header", header))
            .child(part("List", list))
            .children(
                states
                    .into_iter()
                    .map(|(caption, state)| part(caption, widgets::group(t).child(state))),
            ),
    )
}

fn search(state: &AppState, t: &theme::Theme) -> El {
    let field = widgets::search_editor(t, &state.settings_search, SEARCH, "Find a setting", |s| {
        &mut s.settings_search
    });
    widgets::search_field(
        t,
        field,
        SEARCH,
        "gallery-clear",
        !state.settings_search.text.is_empty(),
        |s, _| s.settings_search.clear(),
    )
}

fn buttons(t: &theme::Theme, compact: bool) -> El {
    let kit = t.kit(t.settings_surface);
    let variants = [
        ("Neutral", ButtonVariant::Neutral),
        ("Submit", ButtonVariant::Submit),
        ("Danger", ButtonVariant::Danger),
        ("Warning", ButtonVariant::Warning),
        ("Outline", ButtonVariant::Outline),
        ("Ghost", ButtonVariant::Ghost),
    ];
    let mut rows = vec![state_row(
        t,
        compact,
        "Common actions",
        widgets::actions([
            Button::new("Save")
                .variant(ButtonVariant::Submit)
                .build(&kit)
                .key(PRIMARY_BUTTON),
            Button::new("Cancel").build(&kit).key(SECONDARY_BUTTON),
            Button::new("Remove")
                .variant(ButtonVariant::Danger)
                .build(&kit),
            Button::new("Restore").disabled(true).build(&kit),
        ]),
    )];
    rows.extend(variants.map(|(name, variant)| {
        state_row(
            t,
            compact,
            name,
            widgets::actions([
                Button::new("Enabled").variant(variant).build(&kit),
                Button::new("Disabled")
                    .variant(variant)
                    .disabled(true)
                    .build(&kit),
            ]),
        )
    }));
    rows.push(state_row(
        t,
        compact,
        "Icon button",
        controls::icon_button(
            "gallery-star",
            "Bookmark",
            &icons::STAR,
            theme::ICON_BUTTON,
            t,
        )
        .focusable(true)
        .on_press(|_: &mut AppState| {}),
    ));
    section("gallery-controls", "Buttons", t, rows)
}

fn switches(t: &theme::Theme, compact: bool) -> El {
    let kit = t.kit(t.settings_surface);
    let rows = [("Off", false), ("On", true)].map(|(caption, on)| {
        state_row(
            t,
            compact,
            caption,
            super::components::liquid_switch::indicator(&kit, on),
        )
    });
    section("gallery-switches", "Switches", t, rows)
}

fn selection(t: &theme::Theme) -> El {
    let rows = [("History", &icons::HISTORY), ("Bookmarks", &icons::STAR)]
        .into_iter()
        .enumerate()
        .map(|(i, (label, glyph))| {
            // The first row is selected; hover the other to see its highlight.
            controls::result_row(t, i == 0, theme::ROW_RADIUS)
                .h(theme::ROW_HEIGHT)
                .px(theme::ROW_PADDING)
                .gap(theme::ROW_GAP)
                .child(icon(glyph, theme::ICON).color(t.icon))
                .child(text(label).color(t.text))
        });
    widgets::section(
        "gallery-results",
        &icons::CHECK,
        "Selection",
        t,
        widgets::group(t).children(rows),
    )
}

/// Text that does not fit: a name too long for its row, and an address with no break opportunity.
fn long_content(t: &theme::Theme) -> El {
    let rows = [
        "A very long page title that keeps going well past the end of the row it was given",
        "https://example.com/an/address/with/no/spaces/at/all/that/cannot/wrap/anywhere/useful/at/this/width",
    ]
    .map(|label| {
        controls::result_row(t, false, theme::ROW_RADIUS)
            .h(theme::ROW_HEIGHT)
            .px(theme::ROW_PADDING)
            .gap(theme::ROW_GAP)
            .child(icon(&icons::HISTORY, theme::ICON).color(t.icon))
            .child(text(label).color(t.text).truncate().w_full())
    });
    widgets::section(
        "gallery-long",
        &icons::LINK,
        "Long content",
        t,
        widgets::group(t).children(rows),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_search_restores_keyboard_focus() {
        for dark in [false, true] {
            let mut state = AppState::new(None);
            state.settings_search.insert("tabs");
            let mut runtime =
                elaris_ui::Runtime::new(state, view, (480., 720.), elaris_ui::Env::new(dark, 1.));
            runtime.set_system_reduced_motion(true);
            // The scrolling sheet settles over a few frames before its controls sit where they will stay.
            for _ in 0..3 {
                runtime.frame(0.016);
            }
            let [x, y, w, h] = runtime
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("gallery-clear"))
                .unwrap()
                .rect;
            let (x, y) = (x + w / 2., y + h / 2.);
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.016);
            assert!(runtime.state.settings_search.text.is_empty());
            assert!(
                runtime
                    .elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some(SEARCH) && e.focused)
            );
        }
    }

    /// Presses the control with `key` in a window tall enough to show the whole sheet.
    fn press(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} missing"))
            .rect;
        let (x, y) = (x + w / 2., y + h / 2.);
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.016);
    }

    fn tall_runtime(dark: bool) -> elaris_ui::Runtime<AppState> {
        let mut runtime = elaris_ui::Runtime::new(
            AppState::new(None),
            view,
            (1000., 3000.),
            elaris_ui::Env::new(dark, 1.),
        );
        runtime.set_system_reduced_motion(true);
        for _ in 0..3 {
            runtime.frame(0.016);
        }
        runtime
    }

    #[test]
    fn the_theme_switch_overrides_the_system_appearance_and_flips_back() {
        DARK.set(None);
        let mut runtime = tall_runtime(false);
        press(&mut runtime, THEME_SWITCH);
        assert_eq!(DARK.get(), Some(true));
        press(&mut runtime, THEME_SWITCH);
        assert_eq!(DARK.get(), Some(false));
        DARK.set(None);
    }

    #[test]
    fn toast_buttons_show_toasts() {
        let mut runtime = tall_runtime(false);
        press(&mut runtime, TOAST_PLAIN);
        press(&mut runtime, TOAST_DETAIL);
        let shown = &runtime.state.toasts.shown;
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].toast.message, "Closed 3 tabs");
    }

    /// Every key a capture relies on must exist, or its hover and focus shots would silently show nothing.
    #[test]
    fn capture_targets_exist_at_every_size() {
        for size in [(1280., 860.), (640., 860.), (480., 720.)] {
            let mut runtime = elaris_ui::Runtime::new(
                AppState::new(None),
                view,
                size,
                elaris_ui::Env::new(false, 1.),
            );
            runtime.set_system_reduced_motion(true);
            for _ in 0..3 {
                runtime.frame(0.016);
            }
            for key in [SEARCH, PRIMARY_BUTTON, SECONDARY_BUTTON, "gallery-star"] {
                assert!(
                    runtime.presented(key).is_some(),
                    "{key} missing at {size:?}"
                );
            }
        }
    }
}
