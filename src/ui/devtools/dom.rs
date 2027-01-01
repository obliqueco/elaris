// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris::engine_api::devtools::Node;
use elaris_ui::{Color, Span, icon, rich};

const DOM: &str = "devtools-dom";

pub(super) fn selector(node: &Node) -> String {
    let mut label = node.name.to_ascii_lowercase();
    if let Some(id) = node.attributes.get("id") {
        label.push('#');
        label.push_str(id);
    }
    if let Some(classes) = node.attributes.get("class") {
        for class in classes.split_whitespace().take(3) {
            label.push('.');
            label.push_str(class);
        }
    }
    label
}

fn markup(node: &Node, collapsed: bool, theme: &Theme) -> El {
    let [tag, value, _] = theme.syntax();
    let mut line = String::new();
    let mut spans = Vec::new();
    let mut append = |string: &str, color: Color| {
        let start = line.len();
        line.push_str(string);
        spans.push(Span::new(start, line.len()).color(color));
    };
    let name = node.name.to_ascii_lowercase();
    match node.r#type.as_str() {
        "element" => {
            append(&format!("<{name}"), tag);
            for (key, val) in node.attributes.iter().take(20) {
                append(&format!(" {key}=\""), tag.mix(theme.text, 0.43));
                append(&val.chars().take(180).collect::<String>(), value);
                append("\"", tag);
            }
            append(">", tag);
            if collapsed {
                append("…", theme.text_muted);
                append(&format!("</{name}>"), tag);
            }
        }
        "text" | "comment" => {
            let snippet = node.text.trim().chars().take(240).collect::<String>();
            if node.r#type == "comment" {
                append(&format!("<!-- {snippet} -->"), theme.text_muted);
            } else {
                append(&snippet, theme.text);
            }
        }
        "" => append(&format!("<!DOCTYPE {name}>"), theme.text_muted),
        _ => append(&name, theme.text_muted),
    }
    rich(line, spans)
        .font(type_::MONO_CAPTION.mono())
        .min_w(0.0)
        .shrink()
        .wrap_anywhere()
}

fn dom_row(id: TabId, t: &State, index: usize, theme: &Theme) -> El {
    let (node, depth, children, expanded) = t.tree.row(index);
    let key = node.id;
    let selected = t.selected == key;
    let mut disclosure = el().size(16.0, 19.0).center();
    if children {
        let glyph = if expanded {
            &icons::CHEVRON_DOWN
        } else {
            &icons::CHEVRON_RIGHT
        };
        disclosure = keyboard_reachable(disclosure)
            .key("disclosure")
            .label(if expanded {
                "Collapse node"
            } else {
                "Expand node"
            })
            .child(icon(glyph, 11.0).color(theme.text_muted))
            .on_press(update_tools(id, move |t| t.tree.toggle(key)));
    }
    let badge = if node.scrollable {
        "scroll"
    } else if node.display.contains("flex") {
        "flex"
    } else if node.display.contains("grid") {
        "grid"
    } else {
        ""
    };
    let content = row()
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S1)
        .child(markup(node, children && !expanded, theme))
        .children((!badge.is_empty()).then(|| {
            let ink = theme.syntax()[0];
            text(badge)
                .font(type_::SECTION)
                .color(ink)
                .px(space::S1)
                .h(16.0)
                .border(1.0, ink.alpha(0.65))
                .radius(8.0)
        }));
    let mut entry = row()
        .w_full()
        .min_h(20.0)
        .pl(4.0 + depth.min(12) as f32 * 12.0)
        .pr(space::S2)
        .hover(theme.hover)
        .child(disclosure)
        .child(
            keyboard_reachable(content)
                .label(selector(node))
                .on_press(move |s: &mut AppState| run(s, id, |t| t.select(key))),
        );
    if selected {
        entry = entry.fill(theme.text.alpha(0.12));
    }
    if node.r#type == "element" {
        entry = entry.on_hover_change(move |s: &mut AppState, over, tx| {
            if s.browser.devtools_mut(id).is_some_and(|t| !t.picking) {
                s.browser.inspect(
                    id,
                    if over {
                        Command::Highlight { node: key }
                    } else {
                        Command::Clear
                    },
                );
            }
            tx.live_only();
        });
    }
    entry
}

pub(super) fn tree(id: TabId, t: &State, theme: &Theme) -> El {
    let selected = t.selected;
    let theme = theme.clone();
    let list = col()
        .w_full()
        .growth(elaris_ui::GrowthSpec::default())
        .virtual_rows(
            t.tree.visible.len(),
            20.0,
            move |s: &AppState, index| {
                let t = s.browser.tab(id).unwrap().devtools.as_ref().unwrap();
                format!("dom-{}", t.tree.row(index).0.id).into()
            },
            move |s: &AppState, index| {
                let t = s.browser.tab(id).unwrap().devtools.as_ref().unwrap();
                dom_row(id, t, index, &theme)
            },
        )
        .virtual_rows_version((t.document, t.tree.revision, selected));
    scroll(DOM)
        .grow(1.25)
        .py(space::S1)
        .child(
            el().key(format!("reveal-{}-{}", t.document, t.reveal))
                .absolute(0.0, 0.0)
                .on_mount(move |_: &mut AppState, tx| {
                    tx.scroll_center_in_instant(DOM, format!("dom-{selected}"))
                }),
        )
        .child(list)
}

pub(super) fn breadcrumbs(id: TabId, t: &State, theme: &Theme) -> El {
    let path = t.tree.path(t.selected);
    let mut crumbs = row().w_full().center_y().h(26.0).fill(theme.overlay_well);
    for &key in path.iter().skip(path.len().saturating_sub(4)) {
        let node = t.tree.get(key).unwrap();
        if node.r#type == "document" {
            continue;
        }
        let current = t.selected == key;
        let crumb = keyboard_reachable(row())
            .px(space::S2)
            .h_full()
            .center_y()
            .min_w(0.0)
            .shrink()
            .fill(if current {
                theme.accent.alpha(0.22)
            } else {
                theme.overlay_well
            })
            .hover(theme.hover)
            .child(
                text(selector(node))
                    .font(type_::LABEL)
                    .color(theme.syntax()[0])
                    .truncate()
                    .min_w(0.0)
                    .shrink(),
            )
            .on_press_tx(move |s: &mut AppState, tx| {
                run(s, id, |t| {
                    tx.scroll_center_in_instant(DOM, format!("dom-{key}"));
                    t.select(key)
                });
            });
        crumbs = crumbs.child(crumb);
    }
    crumbs
}
