// SPDX-License-Identifier: GPL-3.0-only

//! Performance: Memory Saver, its mode and the sites it always keeps awake.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Key, icon, row, text, text_input};
use elaris_ui_kit::{Button, SegmentedControl};

use crate::app::AppState;
use crate::ui::components::controls;
use crate::ui::components::widgets::{inline_preference, row_title};
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_memory_saver::MemorySaver;

use super::entry::Entry;
use super::row::{marked, with_detail};
use super::section;

const MEMORY_SAVER: Entry = Entry::new(
    "memory-saver",
    "Memory Saver",
    "Hibernates background tabs to free memory. A tab reloads when you return to it.",
)
.keywords(&[
    "hibernate",
    "sleeping",
    "wake",
    "unload",
    "inactive",
    "ram",
    "memory",
    "tabs",
    "performance",
]);
const KEEP_AWAKE: Entry = Entry::new(
    "keep-awake-sites",
    "Keep a site awake",
    "Add a domain to keep that site and its subdomains running in the background.",
)
.keywords(&[
    "exclude",
    "allow list",
    "memory saver",
    "never hibernate",
    "always keep these sites awake",
    "exceptions",
])
.when(saver_on);
const SPARE_RENDERER: Entry = Entry::new(
    "keep-spare-renderer",
    "Open new tabs faster",
    "Use extra memory to prepare a new tab in the background.",
)
.keywords(&["prewarm", "web content", "performance", "spare renderer"])
.when(AppState::can_set_spare_renderer);

/// With Memory Saver off no tab hibernates, so there is nothing to keep awake.
fn saver_on(state: &AppState) -> bool {
    state.settings.memory_saver != MemorySaver::Off
}

pub(super) const ENTRIES: &[&Entry] = &[&MEMORY_SAVER, &KEEP_AWAKE, &SPARE_RENDERER];

const SITE_FIELD: &str = "keep-awake-site";

/// Memory Saver's sections: its mode, then the sites it always keeps awake.
pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let mode = cx.state.settings.memory_saver;
    let mut sections = vec![mode_section(mode, cx)];
    if saver_on(cx.state) {
        let mut rows = vec![keep_awake(cx)];
        for site in &cx.state.settings.keep_awake_sites {
            rows.push(kept_site(site, cx));
        }
        sections.push(section("Exceptions", cx.theme, rows));
    }
    if cx.state.can_set_spare_renderer() {
        let switch = cx.switch(
            SPARE_RENDERER.id,
            SPARE_RENDERER.title,
            |s| s.settings.keep_spare_renderer,
            |s, next, _| s.set_keep_spare_renderer(next),
        );
        sections.push(section(
            "New tabs",
            cx.theme,
            [marked(
                cx,
                SPARE_RENDERER.key(),
                inline_preference(
                    cx,
                    SPARE_RENDERER.title,
                    SPARE_RENDERER.description,
                    switch.description(SPARE_RENDERER.description),
                ),
            )],
        ));
    }
    sections
}

fn mode_section(mode: MemorySaver, cx: &PageContext) -> El {
    let control = SegmentedControl::new(
        &MemorySaver::ALL.map(MemorySaver::label),
        MemorySaver::ALL.iter().position(|&choice| choice == mode),
    )
    .label(MEMORY_SAVER.title)
    .description(0, MemorySaver::Off.description())
    .description(1, MemorySaver::Balanced.description())
    .description(2, MemorySaver::Maximum.description())
    .min_width(super::shell::control_width(cx))
    .on_pick(|state: &mut AppState, index, _| state.set_memory_saver(MemorySaver::ALL[index]))
    .build(&cx.kit);
    let explanation = match mode {
        MemorySaver::Off => "Background tabs stay active.",
        MemorySaver::Balanced => {
            "Tabs hibernate after 30 minutes or sooner under memory pressure. Favourites stay awake unless memory is critically low."
        }
        MemorySaver::Maximum => {
            "Even Favourites hibernate after 10 minutes or sooner under memory pressure."
        }
    };
    let mut rows = vec![super::row::described(
        cx,
        &MEMORY_SAVER,
        explanation,
        control,
    )];
    if let Some(summary) = freed() {
        rows.push(
            text(summary)
                .key("memory-freed")
                .font(type_::BODY)
                .color(cx.theme.text_muted)
                .wrap(),
        );
    }
    section("Background tabs", cx.theme, rows)
}

fn freed() -> Option<String> {
    match crate::app::memory_saver_freed() {
        (_, 0) => None,
        (0, tabs) => Some(format!(
            "Memory Saver hibernated {} since Elaris started.",
            tabs_label(tabs)
        )),
        (bytes, tabs) => Some(format!(
            "{} freed by hibernating {} since Elaris started.",
            elaris_core::processes::format_memory(bytes),
            tabs_label(tabs)
        )),
    }
}

fn tabs_label(tabs: u64) -> String {
    if tabs == 1 {
        "1 tab".to_owned()
    } else {
        format!("{tabs} tabs")
    }
}

fn keep_awake(cx: &mut PageContext) -> El {
    let theme = cx.theme;
    let input = &cx.state.memory_saver.site_input;
    let field = text_input(input, type_::BODY)
        .key(SITE_FIELD)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .placeholder("mail.example.com", theme.text_muted)
        .label("Site to keep awake")
        .on_edit(|state: &mut AppState| &mut state.memory_saver.site_input)
        .on_input_key(|state: &mut AppState, event, _| {
            if event.key == Key::Enter {
                state.add_keep_awake_site();
                true
            } else {
                false
            }
        });
    let field = row()
        .grow(1.0)
        .min_w(0.0)
        .h(theme::FIELD_HEIGHT)
        .center_y()
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .fill(theme.address_field)
        .border(1.0, theme.control_border)
        .focus_within_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(field);
    let add = Button::new("Add")
        .disabled(input.text.trim().is_empty())
        .on_press(|state: &mut AppState| state.add_keep_awake_site())
        .build(&cx.kit);
    let control = if cx.compact {
        row().w_full()
    } else {
        row().w(theme::PAGE_CONTROL_WIDTH)
    }
    .gap(space::S2)
    .center_y()
    .child(field)
    .child(add);
    let detail = cx.state.memory_saver.site_error.map_or_else(
        || {
            text(KEEP_AWAKE.description)
                .font(type_::BODY)
                .color(theme.text_muted)
                .wrap()
        },
        |error| {
            text(error)
                .font(type_::BODY)
                .color(theme.text)
                .wrap()
                .role("alert")
        },
    );
    with_detail(cx, &KEEP_AWAKE, detail, control)
}

fn kept_site(site: &str, cx: &PageContext) -> El {
    let removed = site.to_owned();
    let remove = controls::icon_button(
        &format!("keep-awake-remove-{site}"),
        &format!("Let {site} hibernate"),
        &icons::CLOSE,
        theme::CLOSE_BUTTON,
        cx.theme,
    )
    .focusable(true)
    .on_press(move |state: &mut AppState| state.remove_keep_awake_site(&removed));
    row()
        .key(format!("keep-awake-{site}"))
        .w_full()
        .justify_between()
        .center_y()
        .child(
            row()
                .gap(space::S2)
                .center_y()
                .min_w(0.0)
                .child(
                    icon(&icons::PAGE, theme::ICON)
                        .color(cx.theme.icon)
                        .a11y_hidden(),
                )
                .child(row_title(site, cx.theme)),
        )
        .child(remove)
}
