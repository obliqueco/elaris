// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris::engine_api::devtools::Message;
use elaris_ui::{Color, GrowthSpec};

fn message(entry: &Message, theme: &Theme) -> El {
    let [blue, orange, _] = theme.syntax();
    let (prefix, ink, fill) = match entry.level.as_str() {
        "error" => ("×", theme.danger, theme.danger.alpha(0.14)),
        "warn" => ("!", orange, orange.alpha(0.11)),
        "input" => ("›", blue, Color::TRANSPARENT),
        "result" => ("‹", theme.text_muted, Color::TRANSPARENT),
        _ => ("", theme.text, Color::TRANSPARENT),
    };
    let mut content = col().grow(1.0).min_w(0.0).child(
        text(&entry.message)
            .font(type_::MONO_CAPTION.mono())
            .color(theme.text)
            .w_full()
            .wrap_anywhere()
            .selectable(true),
    );
    if !entry.file.is_empty() {
        let name = entry.file.rsplit('/').next().unwrap_or_default();
        content = content.child(
            text(format!("{name}:{}", entry.line))
                .font(type_::LABEL)
                .color(blue)
                .truncate()
                .help(&entry.file)
                .selectable(true),
        );
    }
    row()
        .w_full()
        .fill(fill)
        .radius(6.0)
        .padding(space::S1)
        .child(text(prefix).w(18.0).font(type_::LABEL).color(ink))
        .child(content)
}

pub(super) fn view(id: TabId, t: &State, theme: &Theme) -> El {
    let levels = ["All", "Warnings", "Errors"];
    let bar = row()
        .w_full()
        .center_y()
        .padding(space::S1)
        .gap(space::S1)
        .child(button("Clear", theme, false).on_press(update_tools(id, State::clear_log)))
        .child(filter(id, t, theme, "Filter console"))
        .child(
            button(levels[t.level], theme, t.level != 0)
                .help("Cycle message levels")
                .on_press(update_tools(id, move |t| {
                    t.level = (t.level + 1) % levels.len();
                })),
        );
    let query = t.filter.text.to_lowercase();
    let rows = Rows::new(t.log.len(), t.level != 0 || !query.is_empty(), |i| {
        let entry = &t.log[i];
        let level = match t.level {
            1 => entry.level == "warn",
            2 => entry.level == "error",
            _ => true,
        };
        level
            && (query.is_empty()
                || entry.message.to_lowercase().contains(&query)
                || entry.file.to_lowercase().contains(&query))
    });
    let look = theme.clone();
    let no_matches = rows.len == 0 && !t.log.is_empty();
    let keys = rows.clone();
    let first = t.log_revision - t.log.len() as u64;
    let messages = col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len,
            26.0,
            move |_: &AppState, i| format!("log-{}", first + keys.index(i) as u64).into(),
            move |s: &AppState, i| {
                let t = inspector(s, id);
                col()
                    .w_full()
                    .pb(3.0)
                    .child(message(&t.log[rows.index(i)], &look))
            },
        )
        .virtual_rows_version((t.document, t.log_revision, t.level, query));
    let output = col()
        .key("devtools-log")
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: true })
        .padding(space::S1)
        .child(messages)
        .children(no_matches.then(|| {
            text("No matching messages")
                .font(type_::LABEL)
                .color(theme.text_muted)
                .padding(space::S2)
        }));
    let prompt = elaris_ui::text_input(&t.prompt, type_::MONO_CAPTION.mono())
        .key("devtools-prompt")
        .grow(1.0)
        .min_w(0.0)
        .label("Evaluate JavaScript")
        .placeholder("Evaluate JavaScript", theme.text_muted)
        .help("Use Up and Down to recall earlier expressions")
        .caret(theme.text, theme.selection)
        .color(theme.text)
        .try_on_edit(move |s: &mut AppState| Some(&mut s.browser.devtools_mut(id)?.prompt))
        .on_key_preview(move |s: &mut AppState, event, _| {
            use elaris_ui::Key;
            event.mods == Default::default()
                && matches!(event.key, Key::Up | Key::Down)
                && s.browser
                    .devtools_mut(id)
                    .is_some_and(|t| t.recall(event.key == Key::Up))
        })
        .on_submit(move |s: &mut AppState, tx| {
            run(s, id, |t| {
                tx.scroll_to_bottom_instant("devtools-log");
                t.evaluate()
            });
        });
    col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(bar)
        .child(hairline(theme.separator))
        .child(output)
        .child(hairline(theme.separator))
        .child(
            row()
                .w_full()
                .padding(space::S2)
                .center_y()
                .gap(space::S2)
                .child(text("›").font(type_::TITLE).color(theme.syntax()[0]))
                .child(elaris_ui::auto_grow(prompt, 1, 6).grow(1.0).min_w(0.0)),
        )
}
