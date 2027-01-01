// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris::engine_api::devtools::Node;
use elaris_ui::Color;

fn editor(id: TabId, t: &State, theme: &Theme, node: &Node) -> El {
    let kit = theme.kit(theme.overlay_panel);
    let mut fields = row().w_full().gap(space::S1).center_y();
    if node.r#type == "element" {
        fields = fields.child(
            TextInput::new(&t.name)
                .width(Some(88.0))
                .height(26.0)
                .text_style(type_::MONO_CAPTION.mono())
                .label("Attribute name")
                .try_on_edit(move |s: &mut AppState| Some(&mut s.browser.devtools_mut(id)?.name))
                .on_submit(move |s: &mut AppState, tx| {
                    let Some(t) = s.browser.devtools_mut(id) else {
                        return;
                    };
                    t.edit(&t.name.text.clone());
                    tx.focus("devtools-value", false);
                })
                .build(&kit)
                .key("devtools-name"),
        );
    }
    let value = TextInput::new(&t.value)
        .width(None)
        .height(26.0)
        .text_style(type_::MONO_CAPTION.mono())
        .label("Node value")
        .placeholder(if t.name.text == "style" {
            "Add inline CSS"
        } else {
            "Value"
        })
        .try_on_edit(move |s: &mut AppState| Some(&mut s.browser.devtools_mut(id)?.value))
        .on_submit(move |s: &mut AppState, _| run(s, id, State::apply))
        .build(&kit)
        .min_w(0.0)
        .grow(1.0)
        .key("devtools-value");
    fields.child(value).child(
        button("Apply", theme, true)
            .key("devtools-apply")
            .on_press(move |s: &mut AppState| run(s, id, State::apply)),
    )
}

pub(super) fn view(id: TabId, t: &State, theme: &Theme) -> El {
    let mut tabs = row()
        .w_full()
        .fill(theme.overlay_header)
        .center_y()
        .px(space::S1);
    for (i, title) in ["Styles", "Computed", "Layout"].into_iter().enumerate() {
        let active = t.detail == i;
        tabs = tabs.child(
            col()
                .child(
                    button(title, theme, active).on_press(update_tools(id, move |t| t.detail = i)),
                )
                .child(el().h(2.0).w_full().radius(1.0).fill(if active {
                    theme.syntax()[0]
                } else {
                    Color::TRANSPARENT
                })),
        );
    }
    let mut lower = col().w_full().h(0.0).grow(1.0).min_h(0.0);
    if let Some(node) = t.tree.get(t.selected) {
        if node.r#type == "element" {
            let query = t.filter.text.to_lowercase();
            let details = if t.detail == 0 {
                styles::rules(id, t, theme, &query)
            } else {
                styles::properties(id, t, theme, query)
            };
            lower = lower
                .child(tabs)
                .child(row().w_full().padding(space::S1).child(filter(
                    id,
                    t,
                    theme,
                    "Filter properties",
                )));
            if t.detail == 0 {
                lower = lower.child(
                    row()
                        .w_full()
                        .px(space::S1)
                        .child(editor(id, t, theme, node)),
                );
            }
            lower = lower.child(
                scroll("devtools-properties")
                    .padding(space::S2)
                    .child(details),
            );
        } else if matches!(node.r#type.as_str(), "text" | "comment") {
            lower = lower
                .padding(space::S2)
                .child(editor(id, t, theme, node))
                .child(
                    scroll("devtools-text").child(
                        text(&node.text)
                            .font(type_::MONO_CAPTION.mono())
                            .color(theme.text)
                            .wrap_anywhere(),
                    ),
                );
        }
    }
    col()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .child(dom::tree(id, t, theme))
        .child(hairline(theme.separator))
        .child(dom::breadcrumbs(id, t, theme))
        .child(hairline(theme.separator))
        .child(lower)
}
