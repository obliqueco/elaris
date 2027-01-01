// SPDX-License-Identifier: GPL-3.0-only

//! The Task Manager: Ladybird's processes as its own Task Manager lists them, with the browser's
//! processes first, then each site, then the spare processes kept ready for the next site.

mod item;
mod rows;

use elaris_core::processes::{self, Overview, Process};
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, Icon, Key, col, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::controls;
use crate::ui::{
    TASK_MANAGER_SCROLL, TASK_MANAGER_SEARCH, icons,
    theme::{self, Theme},
};

use super::layout::{PageLayout, inset, search_tools};
use super::widgets;
use super::{PageAction, PageContext};

/// Shown for a figure a sleeping tab doesn't have.
const NONE: &str = "—";

pub(super) const ACTIONS: &[PageAction] = &[PageAction {
    label: "End Process",
    enabled: |state| {
        state
            .task_manager
            .selected_process()
            .is_some_and(Process::can_end)
    },
    run: |state, _| state.end_selected_process(),
}];

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    let (state, theme, kit) = (cx.state, cx.theme, &cx.kit);
    let page = &state.task_manager;
    let columns = Columns {
        compact: cx.width - 2.0 * (inset(cx) + space::S1) < theme::PAGE_COMPACT_BREAKPOINT,
        narrow: cx.narrow(),
    };
    let end = Button::new("End Process")
        .variant(ButtonVariant::Danger)
        .disabled(!page.selected_process().is_some_and(Process::can_end))
        .on_press(AppState::end_selected_process)
        .build(kit)
        .key("task-manager-end");
    let toolbar = search_tools(search(cx), end, cx.compact);
    let mut content = col()
        .key("task-manager-content")
        .w_full()
        .gap(if columns.narrow {
            space::S3
        } else {
            theme::PAGE_GROUP_GAP
        });
    if let Some(error) = &page.action_error {
        content = content.child(
            text(format!("The process could not be ended: {error}"))
                .font(type_::BODY)
                .color(theme.text)
                .wrap_anywhere()
                .role("alert"),
        );
    }
    let Some(overview) = &page.overview else {
        let message = match &page.load_error {
            Some(error) => widgets::list_message(&icons::INFO, "Processes unavailable", error, cx),
            None => widgets::loading("Loading processes…", theme),
        };
        return PageLayout::new(TASK_MANAGER_SCROLL, content.child(message)).toolbar(toolbar);
    };
    content = content.child(summary(overview, columns, theme));
    let rows = rows::Rows::new(state, overview);
    if rows.is_empty() && page.input.text.trim().is_empty() {
        content = content.child(widgets::list_message(
            &icons::ACTIVITY,
            "No active processes",
            "Open a website to see its CPU and memory use.",
            cx,
        ));
    } else if rows.is_empty() {
        content = content.child(
            widgets::list_message(
                &icons::SEARCH,
                "No matching tabs or processes",
                "Try a tab title, site, process name or process ID (PID).",
                cx,
            )
            .child(
                cx.clear_search_button(
                    "Clear Search",
                    TASK_MANAGER_SEARCH,
                    AppState::clear_task_manager_search,
                )
                .key("task-manager-empty-clear"),
            ),
        );
    } else {
        content = rows.append(content, cx, columns);
    }
    PageLayout::new(TASK_MANAGER_SCROLL, content)
        .description("CPU and memory use by tab, site and process.")
        .toolbar(toolbar)
}

/// Which of the optional columns fit.
#[derive(Clone, Copy, Hash)]
struct Columns {
    compact: bool,
    narrow: bool,
}

impl Columns {
    fn inset(self) -> f32 {
        if self.narrow {
            space::S2
        } else {
            theme::PAGE_GROUP_PADDING
        }
    }

    fn metric(self, cell: El) -> El {
        let cell = cell.align(Align::End).single_line();
        if self.narrow {
            cell.w(0.0).grow(1.0).min_w(0.0)
        } else {
            cell.w(theme::TASK_MANAGER_METRIC_WIDTH)
        }
    }
}

/// Totals for every process, as the Task Manager's footer gives them.
fn summary(overview: &Overview, columns: Columns, theme: &Theme) -> El {
    let figure = |label: &str, value: String| {
        let line = if columns.narrow {
            row().w_full().justify_between()
        } else {
            row()
        };
        line.gap(space::S1)
            .child(
                text(label.to_owned())
                    .font(type_::BODY)
                    .color(theme.text_muted)
                    .single_line(),
            )
            .child(
                text(value)
                    .font(type_::BODY)
                    .color(theme.text)
                    .single_line(),
            )
    };
    let totals = if columns.narrow {
        col()
    } else {
        row().flex_wrap().center_y().justify_between()
    };
    let totals = totals
        .key("task-manager-summary")
        .w_full()
        .gap(if columns.compact {
            space::S2
        } else {
            theme::PAGE_SECTION_GAP
        })
        .px(columns.inset())
        .py(theme::PAGE_ROW_PADDING)
        .role("status")
        .help("Total CPU and memory for all engine processes. Updates every second.")
        .child(figure("CPU", processes::format_cpu(overview.cpu)))
        .child(figure("Memory", processes::format_memory(overview.memory)))
        .child(
            text(format!(
                "{} · {}",
                processes::plural(overview.sites.len(), "site"),
                processes::plural(overview.count, "process")
            ))
            .font(type_::BODY)
            .color(theme.text_muted)
            .wrap(),
        );
    widgets::group(theme).child(totals)
}

/// A titled group whose heading carries the column labels.
fn section(
    key: &'static str,
    glyph: &'static Icon,
    title: &str,
    columns: Columns,
    theme: &Theme,
    group: El,
) -> El {
    let label = |label: &str| {
        text(label.to_owned())
            .font(theme::PAGE_SECTION_TITLE)
            .color(theme.text_muted)
    };
    let title = widgets::section_heading(glyph, title, theme).px(columns.inset());
    let metrics = row()
        .child(columns.metric(label("CPU")))
        .child(columns.metric(label("Memory")))
        .children((!columns.compact).then(|| {
            label("PID")
                .align(Align::End)
                .w(theme::TASK_MANAGER_PID_WIDTH)
                .single_line()
                .help("Process ID")
        }));
    let heading = if columns.narrow {
        col()
            .w_full()
            .child(title)
            .child(metrics.w_full().px(columns.inset()).pb(space::S1))
    } else {
        title.child(metrics)
    };
    widgets::section_frame(theme)
        .key(key)
        .child(heading)
        .child(group)
}

/// A row with the name leading and the figures in fixed columns after it.
fn metrics_row(
    name: El,
    usage: Option<(f64, u64)>,
    pid: Option<i64>,
    columns: Columns,
    theme: &Theme,
) -> El {
    let figure = |value: String| text(value).font(type_::BODY).color(theme.text_muted);
    let cpu = columns.metric(figure(
        usage.map_or_else(|| NONE.to_owned(), |(cpu, _)| processes::format_cpu(cpu)),
    ));
    let memory = columns.metric(figure(usage.map_or_else(
        || NONE.to_owned(),
        |(_, memory)| processes::format_memory(memory),
    )));
    let content = if columns.compact {
        col()
            .pb(space::S2)
            .child(
                row()
                    .w_full()
                    .min_h(theme::TASK_MANAGER_ROW_HEIGHT)
                    .center_y()
                    .child(name),
            )
            .child(row().w_full().justify_end().child(cpu).child(memory))
    } else {
        row()
            .h(theme::TASK_MANAGER_ROW_HEIGHT)
            .center_y()
            .child(name)
            .child(cpu)
            .child(memory)
            .child(
                figure(pid.map(|pid| pid.to_string()).unwrap_or_default())
                    .align(Align::End)
                    .w(theme::TASK_MANAGER_PID_WIDTH)
                    .single_line(),
            )
    };
    content
        .w_full()
        .px(columns.inset())
        .radius(theme::ROW_RADIUS)
        .continuous_corners()
        .hover(theme.hover)
        .focus_ring(theme::FOCUS_WIDTH, -1.0, theme.focus)
}

fn name_and_note(name: &str, note: &str, strong: bool, columns: Columns, theme: &Theme) -> El {
    let line = |label: &str| {
        let line = text(label.to_owned()).single_line().truncate();
        if columns.compact {
            line.w_full()
        } else {
            line.shrink()
        }
    };
    let content = if columns.compact {
        col()
    } else {
        row().gap(space::S2).center_y()
    };
    content
        .grow(1.0)
        .min_w(0.0)
        .child(
            line(name)
                .font(if strong {
                    theme::PAGE_ROW_TITLE
                } else {
                    type_::BODY
                })
                .color(theme.text),
        )
        .children((!note.is_empty()).then(|| {
            let note = line(note).font(type_::BODY).color(theme.text_muted);
            if columns.compact {
                note
            } else {
                note.w(0.0)
                    .min_w(theme::TASK_MANAGER_NOTE_MIN_WIDTH)
                    .grow(1.0)
            }
        }))
}

fn search(cx: &PageContext) -> El {
    let page = &cx.state.task_manager;
    let field = widgets::search_editor(
        cx.theme,
        &page.input,
        TASK_MANAGER_SEARCH,
        "Search tabs and processes",
        |state| &mut state.task_manager.input,
    )
    .on_input_change(AppState::task_manager_search_changed)
    .on_input_key(|_: &mut AppState, event, tx| {
        if event.key == Key::Escape {
            tx.focus(crate::ui::VIEWPORT, false);
            true
        } else {
            false
        }
    });
    cx.search_field(
        field,
        TASK_MANAGER_SEARCH,
        "task-manager-search-clear",
        !page.input.text.is_empty(),
        AppState::clear_task_manager_search,
    )
}
