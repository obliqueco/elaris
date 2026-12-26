// SPDX-License-Identifier: GPL-3.0-only

use crate::app::{AppState, space_actions::SpaceEditor};
use crate::ui::components::{menu::Dropdown, widgets};
use crate::ui::theme::Theme;
use elaris_core::address::SearchEngine;
use elaris_core::context::ProfileId;
use elaris_core::profiles::ProfileState;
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
    width: f32,
    platform_popup: bool,
    overlays: &mut Vec<El>,
) -> El {
    let current = state
        .spaces_ui
        .editor
        .as_ref()
        .and_then(|editor| editor.engine.clone());
    let picker = Dropdown::new(AppState::SPACE_SEARCH_ENGINE_PICKER, "Search engine")
        .pill()
        .width(width)
        .options(engine_options(state))
        .current(current)
        .on_choose(AppState::pick_space_engine);
    if platform_popup {
        picker.build_platform_popup(state, theme)
    } else {
        picker.build(state, theme, overlays)
    }
}

/// The dropdown of profiles the space being made or edited can browse with.
pub(super) fn profile_picker(
    state: &AppState,
    theme: &Theme,
    width: f32,
    platform_popup: bool,
    overlays: &mut Vec<El>,
) -> El {
    let current = state
        .spaces_ui
        .editor
        .as_ref()
        .map_or(state.browser.active_profile(), |editor| editor.profile);
    let mut options: Vec<_> = state
        .profile_list()
        .iter()
        .filter(|profile| profile.state == ProfileState::Active)
        .map(|profile| (profile.id, profile.name.clone()))
        .collect();
    if !options.iter().any(|(id, _)| *id == current) {
        let name = if current == ProfileId::DEFAULT {
            "Default"
        } else {
            "Unavailable profile"
        };
        options.insert(0, (current, name.to_owned()));
    }
    let picker = Dropdown::new(AppState::SPACE_PROFILE_PICKER, "Profile")
        .pill()
        .width(width)
        .options(options)
        .current(current)
        .on_choose(AppState::pick_space_profile);
    if platform_popup {
        picker.build_platform_popup(state, theme)
    } else {
        picker.build(state, theme, overlays)
    }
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
            250.0,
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
