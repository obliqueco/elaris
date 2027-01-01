// SPDX-License-Identifier: GPL-3.0-only

use crate::app::{AppState, space_actions::SpaceEditor};
use crate::ui::components::{menu::Dropdown, widgets};
use crate::ui::theme::Theme;
use elaris_core::address::SearchEngine;
use elaris_core::context::ContainerId;
use elaris_ui::El;

pub(super) fn name(theme: &Theme, editor: &SpaceEditor) -> El {
    widgets::try_search_editor(theme, &editor.name, "space-name", "Space name", |state| {
        state.spaces_ui.editor.as_mut().map(|e| &mut e.name)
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
    let control = Dropdown::new(AppState::SPACE_PROFILE_PICKER, "Share Profile with")
        .options(options)
        .current(editor.profile)
        .lead(|state, theme, profile| {
            let info = state.container_info((*profile)?, ContainerId::DEFAULT)?;
            Some(crate::ui::profiles::container_icon(info, theme))
        })
        .on_choose(AppState::pick_space_profile)
        .width(theme.widen(122.0))
        .pill(24.0);
    if crate::ui::components::menu::native_menus(state) {
        control.build_platform_popup(state, theme)
    } else {
        control.build(state, theme, overlays)
    }
}
