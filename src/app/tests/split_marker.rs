// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Runtime};

use super::*;

fn rect(runtime: &Runtime<AppState>, key: &str) -> [f32; 4] {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

#[test]
fn a_split_tab_marker_is_vertically_centred_on_its_row() {
    let mut state = AppState::new(Some("one.example"));
    let favourite = state.browser.active_tab().unwrap().id();
    let regular = state.browser.open_tab("two.example").unwrap();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    state.activate(favourite);
    state.place_split_tab(regular, 1);
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.frame(1.0);

    let row = rect(&runtime, &format!("tab-{}", regular.raw()));
    let marker = rect(&runtime, &format!("split-tab-marker-{}", regular.raw()));
    assert_eq!(marker[1] + marker[3] / 2.0, row[1] + row[3] / 2.0);
}
