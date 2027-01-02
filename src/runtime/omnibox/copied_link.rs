// SPDX-License-Identifier: GPL-3.0-only

//! The offer to open a web link the user copied.

use reqwest::Url;

use super::{Action, Glyph, MAX_SUGGESTIONS, Section, Suggestion, editing_address};

/// Longer text is not parsed: nobody copies such a link to open it by hand.
const MAX_LENGTH: usize = 2048;

/// What the clipboard held when the omnibox opened or its window last came back to the front.
#[derive(Default)]
pub(crate) struct CopiedLink {
    pub(super) url: Option<String>,
    /// The clipboard has to be read again.
    wanted: bool,
    /// A read is running. Another waits for it: macOS may be asking the user about this one, and
    /// answering that brings the window back to the front.
    reading: bool,
    /// The last answer, for the clipboard revision it was read at.
    last: Option<(u64, Option<String>)>,
}

impl CopiedLink {
    pub(super) fn clear(&mut self) {
        self.url = None;
        self.wanted = false;
    }

    /// Asks for another read, keeping the link until it answers.
    pub(super) fn refresh(&mut self) {
        self.wanted = true;
    }

    pub(super) fn wanted(&self) -> bool {
        self.wanted && !self.reading
    }

    /// Answers from the last read if the clipboard has not changed since.
    pub(crate) fn answer_unchanged(&mut self, revision: Option<u64>) -> Option<Option<String>> {
        let (last, url) = self.last.as_ref()?;
        if Some(*last) != revision {
            return None;
        }
        self.wanted = false;
        Some(url.clone())
    }

    pub(crate) fn start_read(&mut self) {
        self.wanted = false;
        self.reading = true;
    }

    /// Ends the read started at `revision` and answers from its `text`, unless another is wanted.
    /// A failed read is not remembered, so the next one tries again. On macOS it is: the user may
    /// have refused it, and trying again would ask them again.
    pub(crate) fn finish_read(
        &mut self,
        revision: Option<u64>,
        text: Option<&str>,
    ) -> Option<Option<String>> {
        self.reading = false;
        let url = text.and_then(copied_link);
        self.last = revision
            .filter(|_| text.is_some() || cfg!(target_os = "macos"))
            .map(|revision| (revision, url.clone()));
        (!self.wanted).then_some(url)
    }
}

/// The address in `text` when it is one web link and nothing else. A link that carries a user name
/// or password is left out, as its row would show them.
pub(super) fn copied_link(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > MAX_LENGTH || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

/// Offers `url` after the first row, which Enter opens, or as the only row of an empty field.
pub(crate) fn add_copied_link(suggestions: &mut Vec<Suggestion>, url: &str) {
    suggestions.retain(|existing| {
        !matches!(&existing.action, Action::Navigate(other) | Action::VisitRecent(other)
            if other == url)
    });
    suggestions.insert(
        suggestions.len().min(1),
        Suggestion {
            section: Section::Navigate,
            title: "Open copied link".to_owned(),
            detail: editing_address(url).into_owned(),
            glyph: Glyph::Link,
            action: Action::Navigate(url.to_owned()),
        },
    );
    suggestions.truncate(MAX_SUGGESTIONS);
}
