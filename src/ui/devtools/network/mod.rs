// SPDX-License-Identifier: GPL-3.0-only

mod details;

use super::*;
use crate::browser::devtools::network::Entry;
use crate::ui::components::controls::icon_button_style;
use elaris_ui::{Color, GrowthSpec};

fn size(bytes: u64) -> String {
    match bytes {
        ..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1048576.0),
    }
}

fn time(us: i64) -> String {
    match us {
        ..=0 => "0 ms".into(),
        1..1000 => format!("{us} µs"),
        1000..1_000_000 => format!("{:.1} ms", us as f64 / 1000.0),
        _ => format!("{:.2} s", us as f64 / 1000000.0),
    }
}

fn bar(id: TabId, t: &State, theme: &Theme) -> El {
    let (label, icon) = if t.network.paused {
        ("Resume recording", &icons::PLAY)
    } else {
        ("Pause recording", &icons::PAUSE)
    };
    row()
        .w_full()
        .center_y()
        .padding(space::S1)
        .gap(space::S1)
        .child(
            icon_button_style("network-record", label, icon, 26.0, theme).on_press(
                move |s: &mut AppState| {
                    run(s, id, |t| {
                        t.network.paused = !t.network.paused;
                        Some(Command::Record {
                            enabled: !t.network.paused,
                        })
                    })
                },
            ),
        )
        .child(
            button("Clear", theme, false)
                .key("network-clear")
                .on_press(update_tools(id, |t| t.network.clear())),
        )
        .child(filter(id, t, theme, "Filter requests"))
        .child(
            button("Failed", theme, t.network.failed_only)
                .key("network-failed")
                .role("switch")
                .checked(t.network.failed_only)
                .label("Show only failed requests")
                .help("Show network errors and HTTP status codes of 400 or higher")
                .on_press(update_tools(id, |t| {
                    t.network.failed_only = !t.network.failed_only;
                })),
        )
        .child(
            icon_button_style("network-reload", "Reload page", &icons::RELOAD, 26.0, theme)
                .on_press(move |s: &mut AppState| {
                    if s.browser.devtools_mut(id).is_some() {
                        s.browser.reload(id);
                    }
                }),
        )
}

fn name(url: &str) -> &str {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .trim_end_matches('/');
    path.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(url)
}

fn columns(entry: Option<&Entry>, theme: &Theme, width: f32) -> El {
    let ink = if entry.is_some() {
        theme.text
    } else {
        theme.text_muted
    };
    let cell = |value: &str, color: Color| {
        text(value)
            .font(type_::LABEL)
            .color(color)
            .single_line()
            .truncate()
    };
    let mut cells = row()
        .w_full()
        .center_y()
        .px(space::S2)
        .gap(space::S1)
        .child(
            cell(entry.map_or("Name", |e| name(&e.request.url)), ink)
                .grow(1.0)
                .min_w(0.0),
        );
    if width < 160.0 {
        return cells;
    }
    if width >= 220.0 {
        cells = cells.child(
            cell(
                entry.map_or("Method", |e| &e.request.method),
                theme.text_muted,
            )
            .w(54.0),
        );
    }
    let response = entry.and_then(|e| e.response.as_ref());
    let transfer = entry.and_then(|e| e.transfer.as_ref());
    let status = match (entry, response) {
        (None, _) => "Status".into(),
        _ if transfer.is_some_and(|t| t.error.is_some()) => "Failed".into(),
        (_, Some(r)) => r.status.to_string(),
        _ if transfer.is_some() => "—".into(),
        _ => "Pending".into(),
    };
    let status_color = if entry.is_some_and(Entry::failed) {
        theme.danger
    } else if response.is_some() {
        theme.syntax()[2]
    } else {
        theme.text_muted
    };
    cells = cells.child(cell(&status, status_color).w(52.0));
    if width < 290.0 {
        return cells;
    }
    if width >= 520.0 {
        cells = cells.child(
            cell(
                entry.map_or("Initiator", |e| &e.request.initiator),
                theme.text_muted,
            )
            .w(80.0),
        );
    }
    if width >= 365.0 {
        let bytes = match (entry, transfer) {
            (None, _) => "Size".into(),
            _ if response.is_some_and(|r| !r.cache.is_empty()) => "Cache".into(),
            (_, Some(t)) => size(t.size),
            _ => "—".into(),
        };
        cells = cells.child(cell(&bytes, ink).w(62.0));
    }
    let duration = match (entry, transfer) {
        (None, _) => "Time".into(),
        (_, Some(t)) => time(t.elapsed),
        _ => "—".into(),
    };
    cells.child(cell(&duration, ink).w(65.0))
}

fn requests(id: TabId, t: &State, theme: &Theme, width: f32, indices: Rows) -> El {
    if indices.len == 0 {
        let label = if !t.network.entries.is_empty() {
            "No matching requests"
        } else if t.network.paused {
            "Recording paused"
        } else {
            "Reload the page or make a request to see traffic."
        };
        return col()
            .w_full()
            .h(0.0)
            .grow(1.0)
            .center()
            .padding(space::S3)
            .child(text(label).font(type_::LABEL).color(theme.text_muted));
    }
    let keys = indices.clone();
    let look = theme.clone();
    let rows = col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            indices.len,
            26.0,
            move |s: &AppState, i| {
                let key = inspector(s, id).network.entries[keys.index(i)].request.id;
                format!("request-{key}").into()
            },
            move |s: &AppState, i| {
                let log = &inspector(s, id).network;
                let entry = &log.entries[indices.index(i)];
                let key = entry.request.id;
                let fill = if log.selected == Some(key) {
                    look.selection
                } else if i % 2 == 1 {
                    look.text.alpha(0.035)
                } else {
                    Color::TRANSPARENT
                };
                keyboard_reachable(columns(Some(entry), &look, width))
                    .h(26.0)
                    .fill(fill)
                    .hover(look.hover)
                    .help(&entry.request.url)
                    .on_press(update_tools(id, move |t| t.network.selected = Some(key)))
            },
        )
        .virtual_rows_version((
            t.network.revision,
            t.network.selected,
            t.network.failed_only,
            t.filter.text.clone(),
            width.to_bits(),
        ));
    scroll("network-requests").child(rows)
}

pub(super) fn view(id: TabId, t: &State, theme: &Theme, width: f32) -> El {
    let log = &t.network;
    let query = t.filter.text.trim().to_lowercase();
    let indices = Rows::new(
        log.entries.len(),
        log.failed_only || !query.is_empty(),
        |i| {
            let entry = &log.entries[i];
            (!log.failed_only || entry.failed()) && entry.matches(&query)
        },
    );
    let count = indices.len;
    let mut bytes = 0;
    let mut selected = None;
    for i in 0..count {
        let entry = &log.entries[indices.index(i)];
        bytes += entry.transfer.as_ref().map_or(0, |t| t.size);
        if Some(entry.request.id) == log.selected {
            selected = Some(entry);
        }
    }
    let summary = if count == log.entries.len() {
        format!("{count} request{}", if count == 1 { "" } else { "s" })
    } else {
        format!("{count} of {} requests", log.entries.len())
    };
    let footer = row()
        .w_full()
        .center_y()
        .h(26.0)
        .px(space::S2)
        .gap(space::S2)
        .child(el().size(7.0, 7.0).radius(4.0).fill(if log.paused {
            theme.text_muted
        } else {
            theme.danger
        }))
        .child(
            text(if log.paused { "Paused" } else { "Recording" })
                .font(type_::LABEL)
                .color(theme.text_muted),
        )
        .child(el().grow(1.0))
        .child(
            text(format!("{summary}  ·  {}", size(bytes)))
                .font(type_::LABEL)
                .color(theme.text_muted),
        );
    col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(bar(id, t, theme))
        .child(hairline(theme.separator))
        .child(columns(None, theme, width).h(26.0))
        .child(hairline(theme.separator))
        .child(requests(id, t, theme, width, indices))
        .children(selected.map(|entry| details::view(id, entry, log.detail, theme)))
        .child(hairline(theme.separator))
        .child(footer)
}
