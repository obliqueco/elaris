// SPDX-License-Identifier: GPL-3.0-only

//! Search: the address bar's engine, every engine's keyword, and the user's own engines.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::controls;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::{actions, row_title, setting_with, text_field};
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_core::address::{QUERY_PLACEHOLDER, SearchEngine};

use super::entry::Entry;
use super::row::marked;

const ENGINE: Entry = Entry::new(
    "search-engine",
    "Default search engine",
    "Use this engine for searches from the address bar.",
)
.keywords(&[
    "google",
    "duckduckgo",
    "bing",
    "brave",
    "provider",
    "omnibox",
]);
const KEYWORDS: Entry = Entry::new(
    "search-keywords",
    "Search keywords",
    "Type a keyword, a space and your search to use another engine just once.",
)
.keywords(&["shortcut", "bang", "prefix", "alias"]);
const ADD_ENGINE: Entry = Entry::new(
    "add-search-engine",
    "Add a search engine",
    "Add a custom search engine using its name and search address.",
)
.keywords(&[
    "custom",
    "kagi",
    "url",
    "your search engines",
    "remove",
    "website",
]);
const COPIED_LINKS: Entry = Entry::new(
    "suggest-copied-links",
    "Suggest copied links",
    "Offer to open a web link you copied when you use the address bar. Never in private windows.",
)
.keywords(&["clipboard", "paste", "url", "omnibox"]);

pub(super) const ENTRIES: &[&Entry] = &[&ADD_ENGINE, &ENGINE, &KEYWORDS, &COPIED_LINKS];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let settings = &cx.state.settings;
    let options = SearchEngine::all(&settings.custom_search_engines)
        .map(|engine| (engine, settings.search_engine_label(engine).to_owned()));
    let select = Dropdown::setting("settings-search-engine", ENGINE.title)
        .width(super::shell::control_width(cx))
        .options(options)
        .current(cx.state.settings.search_engine)
        .on_choose(AppState::set_search_engine)
        .build(cx.state, cx.theme, cx.overlays);
    let open = cx.state.search_engine_form.open;
    let toggle = Button::new(if open { "Hide form" } else { "Add engine…" })
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut AppState, tx| {
            state.search_engine_form.open = !state.search_engine_form.open;
            if state.search_engine_form.open {
                tx.focus_when_shown("search-engine-name", true);
            }
        })
        .build(&cx.kit)
        .key("search-engine-toggle")
        .expanded(open);
    let mut rows = vec![super::row::described(cx, &ENGINE, "", select)];
    if open {
        rows.push(add_engine(cx));
    }
    let mut engines =
        SearchEngine::all(&settings.custom_search_engines).map(|engine| keyword(cx, engine));
    if let Some(first) = engines.next() {
        rows.push(marked(cx, KEYWORDS.key(), first.help(KEYWORDS.description)));
    }
    rows.extend(engines);
    let engines = super::section_content(
        "Search engines",
        cx.theme,
        Some(super::row::target(cx, &ADD_ENGINE, toggle)),
        super::settings_rows(cx.theme, rows),
    );
    let copied_links = super::row::preference(
        cx,
        &COPIED_LINKS,
        |state| state.settings.suggest_copied_links,
        AppState::set_suggest_copied_links,
    );
    vec![
        engines,
        super::section("Address bar", cx.theme, [copied_links]),
    ]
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
    let label = match current {
        Some(value) => format!("Edit the keyword for {name}: {value}"),
        None => format!("Add a keyword for {name}"),
    };
    let value = current.unwrap_or("Add keyword").to_owned();
    let edit = Button::new(value.clone())
        .label_with(move |font, ink| {
            text(value)
                .key("label")
                .font(font)
                .color(ink)
                .shrink()
                .single_line()
                .truncate()
        })
        .control_size(elaris_ui_kit::ControlSize::Small)
        .variant(ButtonVariant::Neutral)
        .on_press_tx(move |state: &mut AppState, tx| {
            state.edit_search_keyword(engine);
            tx.focus("search-keyword-input", false);
        })
        .build(&cx.kit)
        .key(format!("search-keyword-edit-{key}"))
        .max_w(theme::PAGE_CONTROL_WIDTH / 2.0)
        .help(&label)
        .description(KEYWORDS.description)
        .label(label);
    if let SearchEngine::Custom(index) = engine {
        return custom_engine(cx, index, edit).key(format!("search-keyword-{key}"));
    }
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

/// One of the user's engines: its name and address, and a button that removes it.
fn custom_engine(cx: &PageContext, index: usize, edit: El) -> El {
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
    setting_with(cx, engine.name(), address, actions([edit, remove]))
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
        "Example Search",
        |state| &mut state.search_engine_form.name,
        AppState::add_search_engine_with_toast,
    );
    let url = text_field(
        theme,
        &form.url,
        "search-engine-url",
        "Search engine address",
        "https://example.com/search?q=%s",
        |state| &mut state.search_engine_form.url,
        AppState::add_search_engine_with_toast,
    );
    let keyword = text_field(
        theme,
        &form.keyword,
        "search-engine-keyword",
        "Search engine keyword, optional",
        "@ex",
        |state| &mut state.search_engine_form.keyword,
        AppState::add_search_engine_with_toast,
    );
    let add = Button::new("Add Engine")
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
        "Replace the search terms in the address with {QUERY_PLACEHOLDER}."
    ))
    .font(type_::BODY)
    .color(theme.text_muted)
    .wrap();
    col()
        .w_full()
        .gap(theme::PAGE_ROW_PADDING)
        .child(
            col()
                .w_full()
                .gap(theme::PAGE_ROW_COPY_GAP)
                .child(row_title(ADD_ENGINE.title, theme))
                .child(detail),
        )
        .child(control)
}
