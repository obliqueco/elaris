// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris::engine_api::devtools::Source;
use elaris_ui::{GrowthSpec, icon};

fn title(source: &Source) -> String {
    let name = source.url.rsplit('/').next().unwrap_or_default();
    if source.inline {
        format!("(inline):{}", source.line)
    } else if name.is_empty() {
        format!("Script {}", source.script)
    } else {
        name.to_owned()
    }
}

fn origin(source: &Source) -> &str {
    source
        .url
        .split_once("://")
        .and_then(|(_, path)| path.split('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("Page")
}

fn file_row(id: TabId, t: &State, theme: &Theme, index: usize, previous: Option<usize>) -> El {
    let mut files = col().w_full();
    let source = &t.sources[index];
    let (document, script, inline) = (source.document, source.script, source.inline);
    let title = title(source);
    let host = origin(source);
    if previous.is_none_or(|i| origin(&t.sources[i]) != host) {
        files = files.child(
            row()
                .w_full()
                .center_y()
                .gap(space::S1)
                .padding(space::S1)
                .child(icon(&icons::FOLDER, 14.0).color(theme.syntax()[0]))
                .child(
                    text(host)
                        .font(type_::LABEL)
                        .color(theme.text)
                        .truncate()
                        .min_w(0.0)
                        .shrink(),
                ),
        );
    }
    let mut file = keyboard_reachable(row())
        .w_full()
        .center_y()
        .gap(space::S1)
        .h(24.0)
        .pl(space::S3)
        .pr(space::S1)
        .radius(6.0)
        .hover(theme.hover)
        .label(&title)
        .help(&source.url)
        .child(icon(&icons::PAGE, 13.0).color(theme.icon))
        .child(
            text(title)
                .font(type_::LABEL)
                .color(theme.text)
                .min_w(0.0)
                .shrink()
                .truncate(),
        )
        .on_press(move |s: &mut AppState| {
            run(s, id, |t| {
                t.scratch = false;
                Some(t.show_source(document, script, inline))
            });
        });
    if !t.scratch && t.source == Some((document, script)) {
        file = file.fill(theme.accent.alpha(0.25));
    }
    files.child(file)
}

pub(super) fn view(id: TabId, t: &State, theme: &Theme, width: f32) -> El {
    let query = t.filter.text.to_lowercase();
    let rows = Rows::new(t.sources.len(), !query.is_empty(), |i| {
        let source = &t.sources[i];
        source.url.to_lowercase().contains(&query) || title(source).to_lowercase().contains(&query)
    });
    let look = theme.clone();
    let files = scroll("devtools-scripts").child(
        col()
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                rows.len,
                24.0,
                move |_: &AppState, i| format!("script-{i}").into(),
                move |s: &AppState, i| {
                    let previous = i.checked_sub(1).map(|j| rows.index(j));
                    file_row(id, inspector(s, id), &look, rows.index(i), previous)
                },
            )
            .virtual_rows_version((t.document, t.source_revision, t.source, query)),
    );
    col()
        .w(width)
        .h_full()
        .min_h(0.0)
        .padding(space::S1)
        .child(row().w_full().child(filter(id, t, theme, "Filter files")))
        .child(files)
}
