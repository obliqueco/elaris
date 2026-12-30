// SPDX-License-Identifier: GPL-3.0-only

use elaris_bookmark_import::Source;

use super::{ImportOptions, Row, Status};

/// How one kind of item fared.
#[derive(Clone, Copy, Default)]
pub(super) struct Tally {
    pub added: usize,
    /// Already in Elaris, so not added again.
    pub skipped: usize,
    /// Some of it couldn't be read or saved.
    pub incomplete: bool,
}

impl Tally {
    pub fn of(added: usize, skipped: usize) -> Self {
        Self {
            added,
            skipped,
            incomplete: false,
        }
    }

    pub fn absorb(&mut self, other: Self) {
        self.added += other.added;
        self.skipped += other.skipped;
        self.incomplete |= other.incomplete;
    }

    fn outcome(self) -> String {
        let present = || format!("{} already in Elaris", grouped(self.skipped));
        let mut outcome = match (self.added, self.skipped) {
            (0, 0) if self.incomplete => return "Couldn’t import".into(),
            (0, 0) => return "None found".into(),
            (0, _) => format!("Nothing new · {}", present()),
            (added, 0) => format!("{} added", grouped(added)),
            (added, _) => format!("{} added · {}", grouped(added), present()),
        };
        if self.incomplete {
            outcome.push_str(" · some missing");
        }
        outcome
    }
}

#[derive(Default)]
pub(super) struct Report {
    /// The browser read and what was asked of it; `None` for a picked file.
    pub source: Option<(Source, ImportOptions)>,
    pub profiles: usize,
    pub spaces: usize,
    pub bookmarks: Tally,
    pub tabs: Tally,
    pub history: Tally,
    pub warnings: Vec<String>,
    pub denied: bool,
    pub dia_export: bool,
}

impl Report {
    pub fn absorb(&mut self, other: Self) {
        self.bookmarks.absorb(other.bookmarks);
        self.tabs.absorb(other.tabs);
        self.history.absorb(other.history);
        self.warnings.extend(other.warnings);
    }

    /// A whole profile is missing, so no kind of item is known to be complete.
    pub fn missing_profiles(&mut self) {
        for tally in [&mut self.bookmarks, &mut self.tabs, &mut self.history] {
            tally.incomplete = true;
        }
    }

    pub fn added(&self) -> usize {
        self.bookmarks.added + self.tabs.added + self.history.added
    }

    fn rows(&self) -> Vec<Row> {
        let supported = self
            .source
            .map(|(source, _)| ImportOptions::ALL.for_source(source));
        [
            (
                "Bookmarks",
                self.bookmarks,
                (|o| o.bookmarks) as fn(ImportOptions) -> bool,
            ),
            ("Open tabs", self.tabs, |o| o.tabs),
            ("Recent history", self.history, |o| o.history),
        ]
        .into_iter()
        .filter_map(|(name, tally, chosen)| {
            let outcome = match (self.source, supported) {
                (Some((source, _)), Some(all)) if !chosen(all) => {
                    format!("Can’t be imported from {}", source.label())
                }
                (Some((_, options)), _) if !chosen(options) => "Not selected".into(),
                // A file holds one kind of item. The others weren't looked for.
                (None, _) if tally.added + tally.skipped == 0 => return None,
                _ => tally.outcome(),
            };
            Some(Row { name, outcome })
        })
        .collect()
    }

    pub fn status(self, name: &str, from_file: bool) -> Status {
        let (tabs, bookmarks, history) =
            (self.tabs.added, self.bookmarks.added, self.history.added);
        let added = self.added();
        let skipped = self.bookmarks.skipped + self.tabs.skipped + self.history.skipped;
        let failed = added + skipped + self.spaces == 0;
        let mut message = if added == 0 {
            format!("Nothing new from {name}")
        } else if tabs == 0 {
            imported_message(bookmarks, history, name)
        } else {
            let tabs = count(tabs, "tab", "tabs");
            let rest = match (bookmarks, history) {
                (0, 0) => String::new(),
                (0, _) | (_, 0) => {
                    format!(" and {}", imported_counts(bookmarks, history))
                }
                _ => format!(", {}", imported_counts(bookmarks, history)),
            };
            format!("Imported {tabs}{rest} from {name}")
        };
        if skipped != 0 {
            message.push_str(&format!(" · {} already in Elaris", grouped(skipped)));
        }
        let mut origin = name.to_owned();
        for (n, one, many) in [
            (self.profiles, "profile", "profiles"),
            (self.spaces, "space", "spaces"),
        ] {
            if n != 0 {
                let part = format!(" · {}", count(n, one, many));
                message.push_str(&part);
                origin.push_str(&part);
            }
        }
        if !self.warnings.is_empty() {
            message.push_str(&format!(". {}", self.warnings.join(" ")));
        }
        Status {
            message,
            failed,
            from_file,
            partial: !failed && !self.warnings.is_empty(),
            needs_disk_access: cfg!(target_os = "macos") && self.denied,
            dia_export: self.dia_export,
            nothing_new: added == 0,
            rows: if failed { Vec::new() } else { self.rows() },
            source: self.source.map(|(source, _)| source),
            origin,
            notes: self.warnings,
        }
    }
}

/// "Imported 12 bookmarks and 3,400 history items from Chrome".
pub(super) fn imported_message(bookmarks: usize, history: usize, from: &str) -> String {
    format!(
        "Imported {} from {from}",
        imported_counts(bookmarks, history)
    )
}

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

fn imported_counts(bookmarks: usize, history: usize) -> String {
    match (bookmarks, history) {
        (_, 0) => count(bookmarks, "bookmark", "bookmarks"),
        (0, _) => count(history, "history item", "history items"),
        _ => format!(
            "{} and {}",
            count(bookmarks, "bookmark", "bookmarks"),
            count(history, "history item", "history items")
        ),
    }
}
