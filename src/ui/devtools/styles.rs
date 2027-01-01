// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_ui::{Span, rich};
use serde_json::Value;

fn property(key: &str, value: &str, theme: &Theme) -> El {
    let label = format!("{key}: {value};");
    rich(
        label,
        vec![Span::new(0, key.len()).color(theme.syntax()[2])],
    )
    .font(type_::MONO_CAPTION.mono())
    .color(theme.text)
    .selectable(true)
    .wrap_anywhere()
    .w_full()
}

fn matches(query: &str, name: &str, value: &str) -> bool {
    query.is_empty() || name.to_lowercase().contains(query) || value.to_lowercase().contains(query)
}

pub(super) fn rules(id: TabId, t: &State, theme: &Theme, query: &str) -> El {
    let mut list = col().w_full().gap(space::S1);
    if let Some(node) = t.tree.get(t.selected)
        && node.r#type == "element"
    {
        let mut attributes = row().w_full().flex_wrap();
        for name in std::iter::once("style").chain(
            node.attributes
                .keys()
                .map(String::as_str)
                .filter(|name| *name != "style"),
        ) {
            let label = if name == "style" {
                "element.style"
            } else {
                name
            };
            let name = name.to_owned();
            attributes = attributes.child(button(label, theme, t.name.text == name).on_press_tx(
                move |s: &mut AppState, tx| {
                    if let Some(t) = s.browser.devtools_mut(id) {
                        t.edit(&name);
                        tx.focus("devtools-value", false);
                    }
                },
            ));
        }
        list = list.child(attributes);
    }
    for entry in t.styles.as_array().into_iter().flatten() {
        let rule = &entry["rule"];
        let selectors = rule["selectors"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "element.style".into());
        let mut block = col().w_full().pl(space::S3);
        let mut visible = false;
        for declaration in rule["declarations"].as_array().into_iter().flatten() {
            let name = declaration["name"].as_str().unwrap_or_default();
            let value = declaration["value"].as_str().unwrap_or_default();
            if !matches(query, name, value) {
                continue;
            }
            let suffix = if declaration["priority"] == "important" {
                " !important"
            } else {
                ""
            };
            let name = name.to_owned();
            let value = format!("{value}{suffix}");
            block = block.child(
                keyboard_reachable(row())
                    .w_full()
                    .hover(theme.hover)
                    .label(format!("Override {name} in element.style"))
                    .help("Edit as an inline override")
                    .child(property(&name, &value, theme).selectable(false))
                    .on_press_tx(move |s: &mut AppState, tx| {
                        if let Some(t) = s.browser.devtools_mut(id) {
                            t.override_style(&name, &value);
                            tx.focus("devtools-value", false);
                        }
                    }),
            );
            visible = true;
        }
        if visible {
            list = list
                .child(hairline(theme.separator))
                .child(
                    text(format!("{selectors} {{"))
                        .font(type_::MONO_CAPTION.mono())
                        .color(theme.text)
                        .wrap_anywhere(),
                )
                .child(block)
                .child(
                    text("}")
                        .font(type_::MONO_CAPTION.mono())
                        .color(theme.text_muted),
                );
        }
    }
    list
}

pub(super) fn properties(id: TabId, t: &State, theme: &Theme, query: String) -> El {
    let detail = t.detail;
    let values = if detail == 1 { &t.computed } else { &t.layout };
    let rows = Rows::new(values.len(), !query.is_empty(), |i| {
        matches(&query, &values[i].0, &values[i].1)
    });
    let keys = rows.clone();
    let look = theme.clone();
    col()
        .w_full()
        .growth(elaris_ui::GrowthSpec::default())
        .virtual_rows(
            rows.len,
            type_::MONO_CAPTION.line_px() + space::S1,
            move |_: &AppState, i| format!("property-{}", keys.index(i)).into(),
            move |s: &AppState, i| {
                let t = inspector(s, id);
                let values = if detail == 1 { &t.computed } else { &t.layout };
                let (key, value) = &values[rows.index(i)];
                property(key, value, &look).pb(space::S1)
            },
        )
        .virtual_rows_version((
            id,
            t.document,
            t.selected,
            detail,
            t.properties_revision,
            query,
            theme.digest(),
        ))
}
