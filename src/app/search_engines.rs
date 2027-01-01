// SPDX-License-Identifier: GPL-3.0-only

//! The Settings forms that add the user's own search engines and change any engine's keyword, and
//! removing engines again.

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use elaris_core::address::{SearchEngine, SearchEngineRef};
use elaris_core::settings::SettingsChange;

/// What is being typed into the Add search engine form, and why the last attempt failed.
#[derive(Default)]
pub(crate) struct SearchEngineForm {
    pub(crate) open: bool,
    pub(crate) name: TextEdit,
    pub(crate) url: TextEdit,
    pub(crate) keyword: TextEdit,
    pub(crate) error: Option<String>,
}

/// The keyword being edited in Settings, and why the last attempt to save it failed.
#[derive(Default)]
pub(crate) struct KeywordForm {
    /// The engine it belongs to, while the form is open.
    pub(crate) engine: Option<SearchEngineRef>,
    pub(crate) input: TextEdit,
    pub(crate) error: Option<String>,
}

impl AppState {
    /// Adds the engine the form describes, or says what is wrong with it.
    #[cfg(test)]
    pub(crate) fn add_search_engine(&mut self) {
        self.add_search_engine_change();
    }

    pub(crate) fn add_search_engine_with_toast(&mut self, tx: &mut Tx) {
        if self.add_search_engine_change() {
            self.toasts.show(tx, "Search engine added");
            tx.focus("search-engine-toggle", tx.by_keys());
        }
    }

    fn add_search_engine_change(&mut self) -> bool {
        self.sync_shared_settings();
        let form = &self.search_engine_form;
        let added = self.settings.add_custom_search_engine(
            &form.name.text,
            &form.url.text,
            &form.keyword.text,
        );
        match added {
            Ok(_) => {
                self.search_engine_form = SearchEngineForm::default();
                self.save_search_engines();
                true
            }
            Err(error) => {
                self.search_engine_form.error = Some(error);
                false
            }
        }
    }

    pub(crate) fn edit_search_keyword(&mut self, engine: SearchEngine) {
        let mut form = KeywordForm {
            engine: Some(SearchEngineRef::new(
                engine,
                &self.settings.custom_search_engines,
            )),
            ..Default::default()
        };
        let keyword = self.settings.search_keyword(engine).unwrap_or_default();
        form.input.replace_text(keyword.to_owned());
        self.keyword_form = form;
    }

    /// Closes the keyword field and puts focus back on the button that opened it.
    pub(crate) fn close_keyword_form(&mut self, tx: &mut Tx) {
        if let Some(engine) = std::mem::take(&mut self.keyword_form).engine {
            let ring = tx.by_keys();
            tx.focus(format!("search-keyword-edit-{}", engine.key()), ring);
        }
    }

    /// Saves the keyword being edited, or says what is wrong with it. Blank turns it off.
    pub(crate) fn save_search_keyword(&mut self, tx: &mut Tx) {
        self.sync_shared_settings();
        let custom = &self.settings.custom_search_engines;
        let engine = self
            .keyword_form
            .engine
            .as_ref()
            .and_then(|engine| engine.resolve(custom));
        // Another window may have removed or replaced the engine.
        let Some(engine) = engine else {
            self.close_keyword_form(tx);
            return;
        };
        let keyword = &self.keyword_form.input.text;
        if let Err(error) = self.settings.set_search_keyword(engine, keyword) {
            self.keyword_form.error = Some(error);
            tx.focus("search-keyword-input", false);
            return;
        }
        self.close_keyword_form(tx);
        let key = engine.config_key(&self.settings.custom_search_engines);
        let keyword = self.settings.search_keyword(engine);
        let change = SettingsChange::SearchKeyword(key.to_owned(), keyword.map(str::to_owned));
        self.save_setting(change);
    }

    /// Removes one of the user's engines. If it was the chosen one, the default takes over.
    #[cfg(test)]
    pub(crate) fn remove_search_engine(&mut self, index: usize) {
        self.remove_search_engine_change(index);
    }

    pub(crate) fn remove_search_engine_with_toast(&mut self, index: usize, tx: &mut Tx) {
        if self.remove_search_engine_change(index) {
            self.toasts.show(tx, "Search engine removed");
        }
    }

    pub(super) fn current_search_engine(&mut self, engine: SearchEngine) -> Option<SearchEngine> {
        let custom = &self.settings.custom_search_engines;
        if let SearchEngine::Custom(index) = engine {
            custom.get(index)?;
        }
        let selected = SearchEngineRef::new(engine, custom);
        self.sync_shared_settings();
        selected.resolve(&self.settings.custom_search_engines)
    }

    fn remove_search_engine_change(&mut self, index: usize) -> bool {
        let Some(engine @ SearchEngine::Custom(index)) =
            self.current_search_engine(SearchEngine::Custom(index))
        else {
            return false;
        };
        let was_chosen = self.settings.search_engine == engine;
        let custom = &self.settings.custom_search_engines;
        if self
            .keyword_form
            .engine
            .as_ref()
            .and_then(|form| form.resolve(custom))
            == Some(engine)
        {
            self.keyword_form = KeywordForm::default();
        }
        self.settings.remove_custom_search_engine(index);
        self.save_search_engines();
        if was_chosen {
            self.save_setting(self.settings.search_engine_change());
        }
        true
    }

    fn save_search_engines(&mut self) {
        let engines = self.settings.custom_search_engines.clone();
        self.save_setting(SettingsChange::SearchEngines(engines));
    }
}
