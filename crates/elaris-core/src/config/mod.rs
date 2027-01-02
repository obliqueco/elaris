// SPDX-License-Identifier: GPL-3.0-only

//! Typed settings and comment-preserving TOML configuration persistence.

mod load;
mod write;

#[cfg(test)]
mod tests;

pub use load::{ConfigLoad, load_or_create, load_shared, load_with, parse};
pub use write::{
    ConfigChange, ResetScope, WriteError, replace_custom_filters, reset_settings, save_shared,
    write_changes,
};

macro_rules! default_config {
    ($accent:literal, $font_prefix:literal, $glass:literal) => {
        concat!(
            "# Elaris Browser configuration\n\n[general]\nconfirm_quit = true\nconfirm_folder_delete = true\n\n[appearance]\nshow_space_name = true\n",
            "# accent = \"", $accent, "\"\nglass = ", $glass, "\nglass_style = \"frosted\"\ntint_opacity = 20\ngrain_enabled = false\ngrain = 40\naddress_bar = \"sidebar\"\ncollapsed_toolbar = true\n",
            "ui_scale = 100\n",
            $font_prefix,
            "font = \"Inter\"\nsidebar_side = \"left\"\nnew_tab_position = \"top\"\nnew_tab_opens = \"command-bar\"\npage_style = \"card\"\n\n[pinned_tabs]\nclose = \"reset-hibernate-switch\"\nrestore_pinned_page = false\nother_sites_in_new_tab = true\nseparate_favourites = false\n\n[tabs]\nswitch_to_link_tabs = false\npeek_click = \"shift\"\n\n[linux]\nrune_compositor = false\n\n[macos]\nshow_dock_tag = true\n\n\n[split_view]\nmax_panes = 2\nall_titles = true\n\n[search]\nengine = \"google\"\nsuggest_copied_links = false\n\n# Add your own search engines, then name one above:\n# [search.engines.kagi]\n# name = \"Kagi\"\n# url = \"https://kagi.com/search?q=%s\"\n# keyword = \"k\"\n\n[downloads]\ndirectory = \"default\"\nask_where_to_save = false\nhide_idle_button = false\n\n[updates]\nautomatic_checks = true\nautomatic_downloads = true\n\n[startup]\nmode = \"restore\"\n\n[pages]\nzoom = 100\nautoplay = \"allow\"\n\n[performance]\nreduce_motion = false\nmemory_saver = \"balanced\"\nkeep_spare_renderer = false\n",
            "\n[privacy]\n# Applies to all windows after Elaris restarts.\nglobal_privacy_control = true\n",
            "\n[content_blocking]\nenabled = true\naggressive = false\neasylist = true\nad_sources = [\"easylist\", \"ublock\", \"brave\", \"urlhaus\"]\neasyprivacy = true\ncookie_notices = false\nannoyances = false\ngerman = false\nfrench = false\nspanish = false\ndisabled_sites = []\n",
        )
    };
}

#[cfg(target_os = "linux")]
const DEFAULT_CONFIG: &str = default_config!("blue", "# ", false);
#[cfg(not(target_os = "linux"))]
const DEFAULT_CONFIG: &str = default_config!("tinted-blue", "", true);

const TINTED_BLUE: &str = "tinted-blue";
const AUTOPLAY_KEY: &str = "autoplay";

/// Where the shared settings file lists the groups it holds.
const SHARING_TABLE: &str = "sharing";
const SHARING_GROUPS: &str = "groups";

// Version 1 is the existing unversioned format. Add a transition only for a format change.
const CONFIG_MIGRATIONS: &[elaris_migrator::ConfigStep] = &[];

fn editable_document(contents: &str) -> Result<toml_edit::DocumentMut, String> {
    let mut document = elaris_migrator::config_document(contents, CONFIG_MIGRATIONS)?;
    // Drop retired controls before validation and before comment-preserving writes.
    for (section, key) in [
        ("general", "ask_new_tab_profile"),
        ("general", "profile_tabs_in_own_space"),
        ("profiles", "switch"),
        ("profiles", "close_previous_window"),
        ("keybindings", "new_profile"),
    ] {
        if let Some(table) = document
            .get_mut(section)
            .and_then(toml_edit::Item::as_table_like_mut)
        {
            table.remove(key);
        }
    }
    for section in ["toolbar", "horizontal_toolbar"] {
        for area in ["start", "end"] {
            if let Some(items) = document
                .get_mut(section)
                .and_then(|toolbar| toolbar.get_mut(area))
                .and_then(toml_edit::Item::as_array_mut)
            {
                items.retain(|item| item.as_str() != Some("profile"));
            }
        }
    }
    Ok(document)
}
