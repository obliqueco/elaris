// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_ui::{GrowthSpec, rich};
use elaris_ui_kit::{CodeEditor, syntax};

fn script(id: TabId, t: &State, theme: &Theme) -> El {
    const BLOCK: usize = 32;
    if t.source.is_none() {
        let label = if t.source_revision == 0 {
            "Loading scripts…"
        } else {
            "No page scripts"
        };
        return col()
            .w_full()
            .h_full()
            .center()
            .child(text(label).font(type_::LABEL).color(theme.text_muted));
    }
    let language = if t.inline { "html" } else { "javascript" };
    let colors = syntax::SyntaxTheme::from_kit(&theme.kit(theme.overlay_panel));
    let style = type_::MONO_CAPTION.mono();
    let muted = theme.text_muted;
    let ink = theme.text;
    let lines = col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            t.code.row_count().div_ceil(BLOCK),
            style.line_px() * BLOCK as f32,
            move |_: &AppState, i| format!("code-{}", i * BLOCK).into(),
            move |s: &AppState, i| {
                let t = s.browser.tab(id).unwrap().devtools.as_ref().unwrap();
                let start = i * BLOCK;
                col()
                    .w_full()
                    .children((start..(start + BLOCK).min(t.code.row_count())).map(|i| {
                        let (line, source) = t.code.row(i);
                        let number = if line == 0 {
                            String::new()
                        } else {
                            line.to_string()
                        };
                        let spans = colors.spans(&syntax::highlight(Some(language), source), 0);
                        row()
                            .w_full()
                            .min_h(style.line_px())
                            .child(text(number).font(style).color(muted).w(45.0))
                            .child(
                                rich(source, spans)
                                    .font(style)
                                    .color(ink)
                                    .w(0.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap_anywhere()
                                    .selectable(true),
                            )
                    }))
            },
        )
        .virtual_overscan(0.25, 0.1)
        .virtual_rows_version((t.document, t.source, t.code.row_count()));
    scroll("devtools-code").padding(space::S2).child(lines)
}

pub(super) fn view(id: TabId, t: &State, theme: &Theme, width: f32) -> El {
    let mut bar = row()
        .w_full()
        .center_y()
        .fill(theme.overlay_header)
        .padding(space::S1)
        .child(button("Page", theme, !t.scratch).on_press(update_tools(id, |t| t.scratch = false)))
        .child(
            button("Snippet", theme, t.scratch).on_press(update_tools(id, |t| t.scratch = true)),
        );
    if t.scratch {
        bar = bar.child(el().grow(1.0)).child(
            button("Run", theme, true)
                .key("devtools-run")
                .help("Run this snippet in the inspected page")
                .on_press(move |s: &mut AppState| {
                    let Some(t) = s.browser.devtools_mut(id) else {
                        return;
                    };
                    let text = t.snippet.text.clone();
                    if !text.trim().is_empty() {
                        switch(s, id, 1);
                        s.browser.inspect(id, Command::Evaluate { text });
                    }
                }),
        );
    }
    let mut body = row().w_full().h(0.0).grow(1.0).min_h(0.0);
    if !t.scratch {
        body = body
            .child(navigator::view(id, t, theme, (width * 0.35).min(210.0)))
            .child(el().w(1.0).h_full().fill(theme.separator))
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .child(script(id, t, theme)),
            );
    } else {
        let editor = CodeEditor::new(&t.snippet)
            .label("JavaScript snippet")
            .placeholder("Write JavaScript to run on this page")
            .language("javascript")
            .style(type_::MONO_CAPTION.mono())
            .width(None)
            .height(t.editor_height.max(80.0))
            .plain()
            .wrap(true)
            .line_numbers(true)
            .scroll_bar(true)
            .try_on_edit(move |s: &mut AppState| Some(&mut s.browser.devtools_mut(id)?.snippet))
            .build(&theme.kit(theme.overlay_panel))
            .key("devtools-snippet");
        body = body.child(
            col()
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .on_layout_tx(move |s: &mut AppState, [_, _, _, height], _| {
                    if let Some(t) = s.browser.devtools_mut(id) {
                        t.editor_height = height;
                    }
                })
                .child(editor),
        );
    }
    col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(bar)
        .child(hairline(theme.separator))
        .child(body)
}
