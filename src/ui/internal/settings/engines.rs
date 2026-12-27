// SPDX-License-Identifier: GPL-3.0-only

//! Search: the address bar's engine and suggestions, every engine's keyword, and the user's engines.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::controls;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::{
    actions, inline_preference, row_title, setting_with, text_field,
};
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_core::address::{QUERY_PLACEHOLDER, SearchEngine};

use super::entry::Entry;
use super::row::{marked, setting};
use super::{captioned_section, section};

const ENGINE: Entry = Entry::new(
    "search-engine",
    "Default search engine",
    "Used for searches from the address bar.",
)
.keywords(&["google", "duckduckgo", "bing", "brave", "provider"]);
const SUGGESTIONS: Entry = Entry::new(
    "search-suggestions",
    "Search suggestions",
    "Sends your search engine what you type, as you type. Never from private windows, and not for engines you add.",
)
.keywords(&["autocomplete", "privacy", "predictions"]);
const KEYWORDS: Entry = Entry::new(
    "search-keywords",
    "Search keywords",
    "Type a keyword, a space and your search to use another engine just once.",
)
.keywords(&["shortcut", "bang", "prefix", "alias"]);
const ADD_ENGINE: Entry = Entry::new(
    "add-search-engine",
    "Add a search engine",
    "Use a search address of your own, such as Kagi.",
)
.keywords(&["custom", "kagi", "url"]);

pub(super) const ENTRIES: &[&Entry] = &[&ENGINE, &SUGGESTIONS, &KEYWORDS, &ADD_ENGINE];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![
        default_engine(cx),
        address_bar(cx),
        keywords(cx),
        custom_engines(cx),
    ]
}

fn default_engine(cx: &mut PageContext) -> El {
    const BUILT_IN: [SearchEngine; 4] = [
        SearchEngine::DuckDuckGo,
        SearchEngine::Google,
        SearchEngine::Bing,
        SearchEngine::Brave,
    ];
    let settings = &cx.state.settings;
    let custom = (0..settings.custom_search_engines.len()).map(SearchEngine::Custom);
    let options: Vec<_> = BUILT_IN
        .into_iter()
        .chain(custom)
        .map(|engine| (engine, settings.search_engine_label(engine).to_owned()))
        .collect();
    let select = Dropdown::new("settings-search-engine", ENGINE.title)
        .options(options)
        .current(cx.state.settings.search_engine)
        .on_choose(AppState::set_search_engine)
        .build(cx.state, cx.theme, cx.overlays);
    super::settings_rows(cx.theme, [setting(cx, &ENGINE, select)])
}

fn address_bar(cx: &mut PageContext) -> El {
    let suggestions = cx.switch(
        SUGGESTIONS.id,
        SUGGESTIONS.title,
        |state| state.settings.search_suggestions,
        |state, next, _| state.set_search_suggestions(next),
    );
    let suggestions = marked(
        cx,
        SUGGESTIONS.key(),
        inline_preference(
            cx,
            SUGGESTIONS.title,
            SUGGESTIONS.description,
            suggestions.description(SUGGESTIONS.description),
        ),
    );
    section("Address bar", cx.theme, [suggestions])
}

fn keywords(cx: &PageContext) -> El {
    let engines = SearchEngine::all(&cx.state.settings.custom_search_engines)
        .map(|engine| keyword(cx, engine));
    let settings = &cx.state.settings;
    let example = SearchEngine::all(&settings.custom_search_engines)
        .filter(|&engine| engine != settings.search_engine)
        .find_map(|engine| {
            let keyword = settings.search_keyword(engine)?;
            let name = settings.search_engine_label(engine);
            Some(format!("Type “{keyword} weather” in the address bar to search {name} without changing your default."))
        });
    captioned_section(
        cx,
        KEYWORDS.title,
        &KEYWORDS,
        example.as_deref(),
        None,
        engines,
    )
}

/// An engine's keyword, with a button that swaps it for a field to change it.
fn keyword(cx: &PageContext, engine: SearchEngine) -> El {
    let settings = &cx.state.settings;
    let name = settings.search_engine_label(engine);
    let key = engine.config_key(&settings.custom_search_engines);
    let form = &cx.state.keyword_form;
    let editing = form
        .engine
        .as_ref()
        .and_then(|form| form.resolve(&settings.custom_search_engines));
    if editing == Some(engine) {
        return edit_keyword(cx, name, key);
    }
    let current = settings.search_keyword(engine);
    let keyword = current.unwrap_or("No keyword");
    let mut detail = text(keyword)
        .font(type_::LABEL)
        .color(cx.theme.text_muted)
        .single_line()
        .max_w(theme::PAGE_CONTROL_WIDTH / 2.0)
        .truncate()
        .help_when_truncated(keyword);
    if current.is_some() {
        detail = detail
            .px(space::S2)
            .py(space::S1)
            .radius(theme::FIELD_RADIUS)
            .fill(cx.theme.overlay_control);
    }
    let (action, label) = match current {
        Some(_) => ("Edit", format!("Edit the keyword for {name}")),
        None => ("Add", format!("Add a keyword for {name}")),
    };
    let edit = Button::new(action)
        .variant(ButtonVariant::Neutral)
        .on_press_tx(move |state: &mut AppState, tx| {
            state.edit_search_keyword(engine);
            tx.focus("search-keyword-input", false);
        })
        .build(&cx.kit)
        .key(format!("search-keyword-edit-{key}"))
        .label(label);
    row()
        .key(format!("search-keyword-{key}"))
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(
            row_title(name, cx.theme)
                .min_w(0.0)
                .grow(1.0)
                .single_line()
                .truncate()
                .help_when_truncated(name),
        )
        .child(detail)
        .child(edit)
}

fn edit_keyword(cx: &PageContext, name: &str, key: &str) -> El {
    let form = &cx.state.keyword_form;
    let input = text_field(
        cx.theme,
        &form.input,
        "search-keyword-input",
        &format!("Keyword for {name}"),
        "No keyword",
        |state| &mut state.keyword_form.input,
        AppState::save_search_keyword,
    );
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(AppState::close_keyword_form)
        .build(&cx.kit)
        .key("search-keyword-cancel");
    let save = Button::new("Save")
        .on_press_tx(AppState::save_search_keyword)
        .build(&cx.kit)
        .key("search-keyword-save");
    let buttons = actions([cancel, save]);
    let line = if cx.compact {
        col().w_full().gap(space::S2).child(input).child(buttons)
    } else {
        row()
            .w_full()
            .gap(space::S2)
            .center_y()
            .child(input.grow(1.0))
            .child(buttons)
    };
    col()
        .key(format!("search-keyword-{key}"))
        .w_full()
        .gap(theme::PAGE_ROW_PADDING)
        .child(row_title(name, cx.theme))
        .child(line)
        .children(form.error.as_deref().map(|error| alert(cx, error)))
}

/// Why a form could not be saved.
fn alert(cx: &PageContext, error: &str) -> El {
    text(error)
        .font(type_::BODY)
        .color(cx.theme.danger)
        .wrap()
        .role("alert")
}

fn custom_engines(cx: &mut PageContext) -> El {
    let mut rows: Vec<El> = (0..cx.state.settings.custom_search_engines.len())
        .map(|index| custom_engine(cx, index))
        .collect();
    rows.push(add_engine(cx));
    section("Your search engines", cx.theme, rows)
}

/// One of the user's engines: its name and address, and a button that removes it.
fn custom_engine(cx: &PageContext, index: usize) -> El {
    let engine = &cx.state.settings.custom_search_engines[index];
    let remove = controls::icon_button(
        &format!("search-engine-remove-{}", engine.key()),
        &format!("Remove {}", engine.name()),
        &icons::CLOSE,
        theme::CLOSE_BUTTON,
        cx.theme,
    )
    .focusable(true)
    .on_press_tx(move |state: &mut AppState, tx| state.remove_search_engine_with_toast(index, tx));
    let address = text(engine.url())
        .font(type_::BODY)
        .color(cx.theme.text_muted)
        .single_line()
        .truncate();
    setting_with(cx, engine.name(), address, remove).key(format!("search-engine-{}", engine.key()))
}

/// The form that adds an engine: a name, an address with %s for the query, and Add.
fn add_engine(cx: &PageContext) -> El {
    let theme = cx.theme;
    let form = &cx.state.search_engine_form;
    let name = text_field(
        theme,
        &form.name,
        "search-engine-name",
        "Search engine name",
        "e.g. Kagi",
        |state| &mut state.search_engine_form.name,
        |state, _| state.add_search_engine(),
    );
    let url = text_field(
        theme,
        &form.url,
        "search-engine-url",
        "Search engine address",
        "https://example.com/search?q=%s",
        |state| &mut state.search_engine_form.url,
        |state, _| state.add_search_engine(),
    );
    let keyword = text_field(
        theme,
        &form.keyword,
        "search-engine-keyword",
        "Search engine keyword, optional",
        "e.g. k",
        |state| &mut state.search_engine_form.keyword,
        |state, _| state.add_search_engine(),
    );
    let add = Button::new("Add engine")
        .disabled(form.name.text.trim().is_empty() || form.url.text.trim().is_empty())
        .on_press_tx(|state: &mut AppState, tx| state.add_search_engine_with_toast(tx))
        .build(&cx.kit);
    let field = |label: &str, input: El| {
        col()
            .w_full()
            .gap(theme::PAGE_ROW_COPY_GAP)
            .child(text(label).font(type_::LABEL).color(theme.text_muted))
            .child(input)
    };
    let name = field("Name", name);
    let keyword = field("Keyword (optional)", keyword);
    let mut fields = col().w_full().gap(space::S3);
    if cx.compact {
        fields = fields.child(name).child(keyword);
    } else {
        fields = fields.child(
            row()
                .w_full()
                .gap(space::S3)
                .equal_columns(2)
                .child(name.grid_cell(0))
                .child(keyword.grid_cell(1)),
        );
    }
    let fields = fields.child(field("Search address", url));
    let mut control = col().w_full().gap(theme::PAGE_ROW_PADDING).child(fields);
    if let Some(error) = &form.error {
        control = control.child(alert(cx, error));
    }
    control = control.child(row().w_full().justify_end().child(add));

    let detail = text(format!(
        "Put {QUERY_PLACEHOLDER} in the address where your search terms go."
    ))
    .font(type_::BODY)
    .color(theme.text_muted)
    .wrap();
    let form = col()
        .w_full()
        .gap(theme::PAGE_ROW_PADDING)
        .child(
            col()
                .w_full()
                .gap(theme::PAGE_ROW_COPY_GAP)
                .child(row_title(ADD_ENGINE.title, theme))
                .child(detail),
        )
        .child(control);
    marked(cx, ADD_ENGINE.key(), form)
}
