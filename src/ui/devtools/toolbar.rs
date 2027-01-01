// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ui::components::controls::icon_button_style;
use crate::ui::components::menu::MenuItem;
use elaris_ui_kit::SegmentedControl;

const PANELS: [&str; 4] = ["Elements", "Console", "Sources", "Network"];
pub(super) const MENU: &str = "devtools-panels";
const SEGMENT: f32 = 76.0;
const OVERFLOW: f32 = 30.0;
const ACTIONS: f32 = 140.0;

fn tabs(
    cx: &mut Cx<AppState>,
    id: TabId,
    app: &AppState,
    theme: &Theme,
    width: f32,
    overlays: &mut Vec<El>,
) -> El {
    let active = inspector(app, id).panel as usize;
    let count = (2..=PANELS.len())
        .rev()
        .find(|&n| tab_width(n) + ACTIONS <= width)
        .unwrap_or(2);
    let width = tab_width(count);
    let mut visible: Vec<_> = (0..count).collect();
    let selected = active.min(count - 1);
    visible[selected] = active;
    let labels = visible.iter().map(|&i| PANELS[i]).collect::<Vec<_>>();
    let mut kit = theme.kit(theme.overlay_panel);
    if let Some(metrics) = &mut kit.metrics.segmented {
        metrics.padding_x = space::S1;
    }
    let segments = SegmentedControl::new(&labels, Some(selected))
        .width(Some(count as f32 * SEGMENT))
        .label("Developer tools")
        .on_pick(move |s: &mut AppState, index, _| switch(s, id, visible[index]))
        .build(&kit);
    let mut fallback = row().w(width).center().child(segments);
    if count < PANELS.len() {
        fallback = fallback.child(panel_menu(id, app, theme, OVERFLOW, overlays));
    }
    #[cfg(all(target_os = "macos", elaris_ui = "macos"))]
    {
        let view =
            elaris_ui::SwiftView::custom("DevToolsTabs", format!("{count}:{active}"), fallback)
                .color_scheme(theme.glass_scheme());
        cx.native_view("devtools-tabs", view)
            .size(width, 40.0)
            .on_native_message(move |s: &mut AppState, message| {
                if let Some(index) = message.split_once(':').and_then(|(_, i)| i.parse().ok()) {
                    switch(s, id, index);
                }
            })
    }
    #[cfg(not(all(target_os = "macos", elaris_ui = "macos")))]
    {
        let _ = cx;
        fallback.key("devtools-tabs")
    }
}

fn panel_menu(id: TabId, app: &AppState, theme: &Theme, size: f32, overlays: &mut Vec<El>) -> El {
    let active = inspector(app, id).panel as usize;
    let trigger = icon_button_style(
        "devtools-more",
        "All panels",
        &icons::CHEVRON_DOWN,
        size,
        theme,
    );
    let mut menu = dropdown(id, MENU, trigger, app);
    for (i, label) in PANELS.into_iter().enumerate() {
        menu = menu.item(
            MenuItem::new(label)
                .checked(active == i)
                .on_select(move |s| {
                    if s.browser.devtools_mut(id).is_some() {
                        s.open_dropdown = None;
                        switch(s, id, i);
                    }
                }),
        );
    }
    menu.build(app, theme, overlays)
        .transition(Transition::none())
}

fn tab_width(count: usize) -> f32 {
    count as f32 * SEGMENT + if count < PANELS.len() { OVERFLOW } else { 0.0 }
}

pub(super) fn header(
    cx: &mut Cx<AppState>,
    id: TabId,
    app: &AppState,
    theme: &Theme,
    width: f32,
    overlays: &mut Vec<El>,
) -> El {
    let state = inspector(app, id);
    let roomy = width >= tab_width(2) + ACTIONS;
    let (size, gap, padding) = if roomy {
        (26.0, space::S1, space::S2)
    } else {
        (24.0, 2.0, 6.0)
    };
    let action = |key, label, icon| {
        icon_button_style(key, label, icon, size, theme)
            .press_scale(1.0)
            .press_motion(Anim::INSTANT, Anim::INSTANT)
    };
    let toggle = action(
        "devtools-pick",
        "Select an element on the page",
        &icons::INSPECT,
    )
    .fill(if state.picking {
        theme.selection
    } else {
        theme.overlay_panel
    })
    .on_press_tx(move |s: &mut AppState, tx| {
        switch(s, id, 0);
        let Some(t) = s.browser.devtools_mut(id) else {
            return;
        };
        t.picking = !t.picking;
        t.hover = 0;
        s.browser.inspect(id, Command::Clear);
        tx.focus(viewport::page_focus_key(&s.browser), false);
    });
    let responsive = action("devtools-responsive", "Responsive mode", &icons::PHONE)
        .role("switch")
        .checked(state.responsive.enabled)
        .fill(if state.responsive.enabled {
            theme.selection
        } else {
            theme.overlay_panel
        })
        .on_press_tx(move |s: &mut AppState, tx| {
            let Some(t) = s.browser.devtools_mut(id) else {
                return;
            };
            t.responsive.enabled = !t.responsive.enabled;
            t.hover = 0;
            s.browser.inspect(id, Command::Clear);
            tx.focus(viewport::page_focus_key(&s.browser), false);
            tx.instant();
            tx.wake_after(std::time::Duration::ZERO);
        });
    let refresh = action("devtools-refresh", "Refresh inspector", &icons::RELOAD).on_press(
        move |s: &mut AppState| {
            run(s, id, |t| {
                t.error = None;
                Some(match (t.document, t.panel) {
                    (0, _) => Command::Open { context: false },
                    (_, Panel::Sources) => Command::Sources,
                    _ => Command::Refresh,
                })
            });
        },
    );
    let close = action("devtools-close", "Close developer tools", &icons::CLOSE).on_press_tx(
        move |s: &mut AppState, tx| {
            if s.browser.devtools_mut(id).is_none() {
                return;
            }
            tx.instant();
            super::toggle(s, id);
            tx.focus(viewport::page_focus_key(&s.browser), false);
        },
    );
    let header = row().w_full().h(40.0).center_y().px(padding).gap(gap);
    // Each side of the centred strip must fit both leading buttons and their gaps.
    if width < tab_width(2) + 2.0 * (padding + 2.0 * (size + gap)) {
        return header
            .justify_between()
            .child(toggle)
            .child(responsive)
            .child(panel_menu(id, app, theme, size, overlays))
            .child(close);
    }
    let actions = || row().w(0.0).grow(1.0).center_y().gap(gap);
    header
        .child(actions().child(toggle).child(responsive))
        .child(
            tabs(cx, id, app, theme, width, overlays)
                .animated_changes()
                .transition(Transition::none()),
        )
        .child(
            actions()
                .justify_end()
                .children(
                    (roomy && matches!(state.panel, Panel::Elements | Panel::Sources))
                        .then_some(refresh),
                )
                .child(close),
        )
}
