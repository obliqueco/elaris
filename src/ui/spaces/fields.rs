// SPDX-License-Identifier: GPL-3.0-only

use crate::app::{AppState, space_actions::SpaceEditor};
use crate::ui::components::{menu::Dropdown, widgets};
use crate::ui::theme::Theme;
use elaris_core::address::SearchEngine;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_ui::El;

pub(super) fn name(theme: &Theme, editor: &SpaceEditor) -> El {
    widgets::search_editor(theme, &editor.name, "space-name", "Space name", |state| {
        &mut state
            .spaces_ui
            .editor
            .as_mut()
            .expect("the field is only built while the editor is open")
            .name
    })
    .on_submit(|state: &mut AppState, tx| state.save_space_editor(tx))
    .autofocus()
}

/// The providers a space can search with, by key, led by "Default" for following the browser's own
/// choice.
pub(crate) fn engine_options(state: &AppState) -> Vec<(Option<String>, String)> {
    let settings = state.space_editor_settings();
    let custom = &settings.custom_search_engines;
    let mut options = vec![(
        None,
        format!(
            "Default ({})",
            settings.search_engine_label(settings.search_engine)
        ),
    )];
    // A space saves only the key, so of engines with the same one only the first can be chosen.
    options.extend(SearchEngine::all(custom).filter_map(|engine| {
        let key = engine.config_key(custom);
        (SearchEngine::from_config_key(key, custom) == Some(engine)).then(|| {
            (
                Some(key.to_owned()),
                settings.search_engine_label(engine).to_owned(),
            )
        })
    }));
    options
}

/// The dropdown of [`engine_options`].
pub(super) fn engine_picker(
    state: &AppState,
    theme: &Theme,
    platform_popup: bool,
    overlays: &mut Vec<El>,
) -> El {
    let current = state
        .spaces_ui
        .editor
        .as_ref()
        .and_then(|editor| editor.engine.clone());
    let control = Dropdown::new(AppState::SPACE_SEARCH_ENGINE_PICKER, "Search engine")
        .options(engine_options(state))
        .current(current)
        .on_choose(AppState::pick_space_engine);
    picker(control, state, theme, platform_popup, overlays)
}

fn picker<T: Clone + PartialEq + 'static>(
    control: Dropdown<T>,
    state: &AppState,
    theme: &Theme,
    platform_popup: bool,
    overlays: &mut Vec<El>,
) -> El {
    let control = control
        .width(theme.widen(164.0).min(188.0))
        .pill(super::editor::field_height(state) - 2.0 * elaris_ui::tok::space::S1);
    if platform_popup {
        control.build_platform_popup(state, theme)
    } else {
        control.build(state, theme, overlays)
    }
}

pub(super) fn profile_picker(
    state: &AppState,
    theme: &Theme,
    editor: &SpaceEditor,
    overlays: &mut Vec<El>,
) -> El {
    let options = state
        .openable_profiles()
        .map(|profile| (Some(profile.id), profile.name.as_str()));
    let mut control = Dropdown::new(AppState::SPACE_PROFILE_PICKER, "Profile")
        .options(options)
        .current(editor.profile)
        .on_choose(AppState::pick_space_profile);
    if editor.target.is_none() {
        control = control.separate_option(None, "New Profile");
    }
    picker(
        control,
        state,
        theme,
        crate::ui::components::menu::native_menus(),
        overlays,
    )
}

pub(super) fn container_picker(
    state: &AppState,
    theme: &Theme,
    profile: ProfileId,
    container: ContainerId,
    overlays: &mut Vec<El>,
) -> El {
    let mut options = vec![(Some(ContainerId::DEFAULT), "None")];
    options.extend(
        state
            .containers_of(profile)
            .unwrap_or_default()
            .iter()
            .map(|info| (Some(info.id), info.name.as_str())),
    );
    if state.browser.profile_lease(profile).is_some() {
        options.push((None, "New Container…"));
    }
    let control = Dropdown::new(AppState::CONTAINER_PICKER, "Container")
        .options(options)
        .current(Some(container))
        .lead(|state, theme, id| {
            let profile = state.spaces_ui.editor.as_ref()?.profile?;
            let info =
                state.container_info(profile, id.filter(|id| *id != ContainerId::DEFAULT)?)?;
            Some(crate::ui::profiles::container_icon(info, theme))
        })
        .on_choose(AppState::pick_space_container);
    picker(
        control,
        state,
        theme,
        crate::ui::components::menu::native_menus(),
        overlays,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;
    use elaris_ui::{Cx, Env, PopupEntry, Runtime, el};

    fn platform_picker(state: &AppState, _: &mut Cx<AppState>) -> El {
        if state.spaces_ui.editor.is_none() {
            return el();
        }
        engine_picker(
            state,
            &theme::for_settings(&state.settings, false),
            true,
            &mut Vec::new(),
        )
    }

    #[test]
    fn the_platform_engine_picker_queues_at_the_field_and_ignores_results_after_close() {
        let state = AppState::new(Some("elaris://newtab"));
        let mut window = Runtime::new(state, platform_picker, (400.0, 300.0), Env::default());
        let first = window.state.browser.active_space();
        window.update(|state, tx| state.open_space_editor(Some(first), tx));
        window.frame(0.0);
        let open = |window: &mut Runtime<AppState>| {
            let (x, y) = window.find("space-search-engine-field").unwrap();
            window.pointer_down(x, y);
            window.pointer_up(x, y);
            window.frame(0.016);
            let menu = window
                .popup_menu()
                .expect("AppKit receives a platform popup request");
            assert!(matches!(&menu.entries()[0], PopupEntry::Item(item) if item.is_checked()));
            assert_eq!(
                window.state.open_dropdown,
                Some(AppState::SPACE_SEARCH_ENGINE_PICKER)
            );
            assert!(window.presented("space-search-engine-menu").is_none());
        };
        open(&mut window);
        window.resolve_popup(None).unwrap();
        window.frame(0.016);
        assert!(window.state.open_dropdown.is_none());
        assert!(window.state.spaces_ui.editor.is_some());

        open(&mut window);
        window.resolve_popup(Some("1")).unwrap();
        window.frame(0.016);
        assert!(
            window
                .state
                .spaces_ui
                .editor
                .as_ref()
                .unwrap()
                .engine
                .is_some()
        );

        // Restore the default to open once more, then replace the editor before the host replies.
        window.update(|state, _| state.pick_space_engine(None));
        window.frame(0.016);
        open(&mut window);
        window.update(|state, tx| {
            state.close_space_editor();
            state.open_space_editor(Some(first), tx);
            // New owner, same stable key, before the first platform answer is processed.
            state.open_keyed_dropdown(AppState::SPACE_SEARCH_ENGINE_PICKER);
        });
        window.resolve_popup(Some("1")).unwrap();
        window.frame(0.016);
        assert!(
            window
                .state
                .spaces_ui
                .editor
                .as_ref()
                .unwrap()
                .engine
                .is_none()
        );
        assert_eq!(
            window.state.open_dropdown,
            Some(AppState::SPACE_SEARCH_ENGINE_PICKER)
        );
    }
}
