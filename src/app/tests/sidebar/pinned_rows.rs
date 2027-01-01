// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_pinned_row_unloads_first_then_closes_for_good_and_goes_back_only_when_away() {
    let mut state = AppState::new(Some("https://home.example/"));
    let pinned = state.browser.active_tab().unwrap().id();
    let favourite = state.browser.open_tab("https://mail.example/").unwrap();
    let regular = state.browser.open_tab("https://regular.example/").unwrap();
    state
        .browser
        .move_tab_to(pinned, TabSection::Pinned, 0)
        .unwrap();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    state.activate(pinned);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    settle(&mut runtime);
    let close = format!("close-{}", pinned.raw());
    let back = format!("pinned-back-{}", pinned.raw());
    let label = |runtime: &elaris_ui::Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .and_then(|element| element.label)
    };
    let go = |runtime: &mut elaris_ui::Runtime<AppState>, url: &'static str| {
        runtime.update(move |state, _| state.browser.tab_mut(pinned).unwrap().url = url.into());
        settle(runtime);
    };

    // On its pinned page, a fragment included: a "-" and no back arrow.
    go(&mut runtime, "https://home.example/#inbox");
    assert_eq!(label(&runtime, &close).as_deref(), Some("Hibernate tab"));
    assert!(element_rect(&runtime, &back).is_none());

    // Away, the "-" still unloads by the setting, and the back arrow sits left of it.
    go(&mut runtime, "https://www.google.com/search?q=astra");
    runtime.update(move |state, _| {
        state.browser.tab_mut(favourite).unwrap().url = "https://login.example/".into();
    });
    settle(&mut runtime);
    assert_eq!(
        label(&runtime, &close).as_deref(),
        Some("Reset and hibernate tab")
    );
    let [back_x, ..] = element_rect(&runtime, &back).unwrap();
    assert!(back_x < element_rect(&runtime, &close).unwrap()[0]);
    assert!(
        element_rect(&runtime, &format!("pinned-back-{}", favourite.raw())).is_none(),
        "favourites never show a back arrow"
    );
    click(&mut runtime, &close);
    let tab = runtime
        .state
        .browser
        .tab(pinned)
        .expect("the - never closes");
    assert!(tab.asleep && !tab.left_pinned_page());
    assert_ne!(runtime.state.browser.active_tab().unwrap().id(), pinned);

    // Hibernated, the button closes it for good, wherever it is, without resetting it first.
    assert_eq!(label(&runtime, &close).as_deref(), Some("Close tab"));
    go(&mut runtime, "https://www.google.com/search?q=astra");
    assert!(element_rect(&runtime, &back).is_some());
    assert_eq!(label(&runtime, &close).as_deref(), Some("Close tab"));
    click(&mut runtime, &close);
    assert!(
        runtime.state.browser.tab(pinned).is_none(),
        "closed for good"
    );
    assert_eq!(
        runtime.state.recently_closed.last().unwrap().url,
        "https://www.google.com/search?q=astra"
    );
    assert!(runtime.state.browser.tab(regular).is_some());
}

#[test]
fn a_pinned_row_shows_a_dash_only_when_its_close_setting_does_something() {
    use elaris_core::settings::PinnedClose;

    let mut state = AppState::new(Some("https://home.example/"));
    let pinned = state.browser.active_tab().unwrap().id();
    let regular = state.browser.open_tab("https://regular.example/").unwrap();
    state
        .browser
        .move_tab_to(pinned, TabSection::Pinned, 0)
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    let close = format!("close-{}", pinned.raw());
    let back = format!("pinned-back-{}", pinned.raw());
    // The close button's label and whether the back arrow shows, by setting, shown tab and URL.
    let mut view = |behaviour, shown, url: &'static str| {
        runtime.update(move |state, _| {
            state.settings.pinned_close = behaviour;
            state.browser.tab_mut(pinned).unwrap().url = url.into();
            state.activate(if shown { pinned } else { regular });
        });
        settle(&mut runtime);
        let label = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(close.as_str()))
            .and_then(|element| element.label);
        (label, element_rect(&runtime, &back).is_some())
    };
    let home = "https://home.example/";
    let away = "https://away.example/";
    let some = |label: &str| Some(label.to_owned());

    assert_eq!(
        view(PinnedClose::SleepSwitch, false, home),
        (some("Hibernate tab"), false)
    );
    assert_eq!(
        view(PinnedClose::SleepSwitch, false, away),
        (some("Hibernate tab"), true)
    );
    assert_eq!(
        view(PinnedClose::ResetSwitch, true, home),
        (some("Switch away"), false)
    );
    assert_eq!(
        view(PinnedClose::ResetSwitch, true, away),
        (some("Reset and switch away"), true)
    );
    assert_eq!(view(PinnedClose::ResetSwitch, false, away), (None, true));
    assert_eq!(
        view(PinnedClose::Switch, true, away),
        (some("Switch away"), true)
    );
    assert_eq!(view(PinnedClose::Switch, false, home), (None, false));
    assert_eq!(view(PinnedClose::Reset, true, home), (None, false));
    assert_eq!(view(PinnedClose::Reset, true, away), (None, true));
    assert_eq!(
        view(PinnedClose::Close, true, home),
        (some("Close tab"), false)
    );
    assert_eq!(
        view(PinnedClose::Close, true, away),
        (some("Close tab"), true)
    );
}
