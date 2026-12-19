// SPDX-License-Identifier: GPL-3.0-only

//! The editable bookmarks format. Entries are ordered by their position in each list.

use std::io;

use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, value};

use super::{Bookmark, BookmarkId, Bookmarks, Favicon, Kind, VERSION};

impl Bookmarks {
    pub fn encode_toml(&self) -> String {
        let mut doc = DocumentMut::new();
        doc["version"] = value(i64::from(VERSION));
        for (name, root) in ["bar", "other"].into_iter().zip(self.roots()) {
            if !root.children().is_empty() {
                doc[name] = Item::ArrayOfTables(encode_entries(root.children()));
            }
        }
        format!(
            "# Elaris bookmarks. Use [[bar]] or [[other]] for a new entry.\n\
             # A link has title and url. A folder has title and no url.\n\
             # Nest entries with [[bar.children]] or [[other.children]].\n\n{doc}"
        )
    }

    /// Decodes a replacement without reusing IDs held by open windows.
    pub fn decode_toml(text: &str, previous: Option<&Self>) -> io::Result<Self> {
        let doc: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            // The parser's full report includes the contents of the offending line.
            invalid(error.message())
        })?;
        check_keys(doc.as_table(), &["version", "bar", "other"])?;
        if let Some(version) = doc.get("version")
            && version.as_integer() != Some(i64::from(VERSION))
        {
            return Err(invalid("Unsupported bookmarks version"));
        }
        let mut bookmarks = Self {
            next_id: previous.map_or(3, |list| list.next_id),
            ..Self::default()
        };
        for (key, root) in [("bar", &mut bookmarks.bar), ("other", &mut bookmarks.other)] {
            let entries = decode_entries(doc.get(key), &mut bookmarks.next_id, 0)
                .map_err(|error| invalid(format!("{key}: {error}")))?;
            root.kind = Kind::Folder { children: entries };
        }
        Ok(bookmarks)
    }
}

fn encode_entries(entries: &[Bookmark]) -> ArrayOfTables {
    let mut list = ArrayOfTables::new();
    for entry in entries {
        let mut table = Table::new();
        table["title"] = value(entry.title.as_str());
        if let Some(url) = entry.url() {
            table["url"] = value(url);
        }
        if let Ok(added) = i64::try_from(entry.added)
            && added != 0
        {
            table["added"] = value(added);
        }
        if let Some(icon) = &entry.favicon {
            let mut favicon = InlineTable::new();
            favicon.insert("width", i64::from(icon.width).into());
            favicon.insert("height", i64::from(icon.height).into());
            favicon.insert("rgba", super::hex::encode(&icon.rgba).into());
            table["favicon"] = value(favicon);
        }
        if !entry.children().is_empty() {
            table["children"] = Item::ArrayOfTables(encode_entries(entry.children()));
        }
        list.push(table);
    }
    list
}

fn decode_entries(
    entries: Option<&Item>,
    next_id: &mut u64,
    depth: u32,
) -> io::Result<Vec<Bookmark>> {
    let Some(entries) = entries else {
        return Ok(Vec::new());
    };
    if entries.as_array().is_some_and(toml_edit::Array::is_empty) {
        return Ok(Vec::new());
    }
    let list = entries
        .as_array_of_tables()
        .ok_or_else(|| invalid("Expected a list of bookmark entries"))?;
    if depth >= 64 {
        return Err(invalid("Folders are nested too deeply"));
    }
    list.iter()
        .enumerate()
        .map(|(index, entry)| {
            decode_entry(entry, next_id, depth)
                .map_err(|error| invalid(format!("entry {}: {error}", index + 1)))
        })
        .collect()
}

fn decode_entry(entry: &Table, next_id: &mut u64, depth: u32) -> io::Result<Bookmark> {
    check_keys(entry, &["title", "url", "added", "favicon", "children"])?;
    let title = entry
        .get("title")
        .and_then(Item::as_str)
        .ok_or_else(|| invalid("Expected a title string"))?;
    let added = match entry.get("added") {
        None => 0,
        Some(value) => value
            .as_integer()
            .and_then(|value| u64::try_from(value).ok())
            .ok_or_else(|| invalid("Expected a non-negative added timestamp"))?,
    };
    let id = BookmarkId::from_raw(*next_id);
    *next_id = next_id
        .checked_add(1)
        .ok_or_else(|| invalid("Too many bookmark entries"))?;
    let kind = match entry.get("url") {
        Some(value) => {
            let url = value
                .as_str()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .ok_or_else(|| invalid("Expected a non-empty URL string"))?;
            if entry.contains_key("children") {
                return Err(invalid("A link cannot contain children"));
            }
            Kind::Link {
                url: url.to_owned(),
            }
        }
        None => Kind::Folder {
            children: decode_entries(entry.get("children"), next_id, depth + 1)?,
        },
    };
    let favicon = entry
        .get("favicon")
        .map(|icon| decode_icon(icon).ok_or_else(|| invalid("Invalid cached favicon")))
        .transpose()?;
    Ok(Bookmark {
        id,
        title: title.to_owned(),
        added,
        favicon,
        kind,
    })
}

fn decode_icon(item: &Item) -> Option<Favicon> {
    let table = item.as_table_like()?;
    let side = |key| {
        let value = u32::try_from(table.get(key)?.as_integer()?).ok()?;
        (1..=Favicon::MAX).contains(&value).then_some(value)
    };
    let (width, height) = (side("width")?, side("height")?);
    let hex = table.get("rgba")?.as_str()?;
    if hex.len() != (width * height * 8) as usize {
        return None;
    }
    Favicon::new(width, height, &super::hex::decode(hex).ok()?)
}

fn check_keys(table: &Table, allowed: &[&str]) -> io::Result<()> {
    if table.iter().any(|(key, _)| !allowed.contains(&key)) {
        return Err(invalid("Unknown bookmark field"));
    }
    Ok(())
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editable_bookmarks_round_trip_tree_order_and_metadata() {
        let text = r#"
            # No IDs, timestamps or icon data required.
            [[bar]]
            title = "Work"

            [[bar.children]]
            title = "Docs"
            url = "https://docs.example/"
            added = 42
            favicon = { width = 1, height = 1, rgba = "ff001080" }

            [[bar.children]]
            title = "Empty folder"

            [[bar]]
            title = "Next"
            url = "https://example.com/?q=\u2603"

            [[other]]
            title = "Other link"
            url = "https://other.example/"
        "#;
        let list = Bookmarks::decode_toml(text, None).unwrap();
        assert_eq!(list.bar()[0].children()[0].added, 42);
        assert_eq!(
            list.bar()[0].children()[0].favicon,
            Favicon::new(1, 1, &[255, 0, 16, 128])
        );
        assert!(list.bar()[0].children()[1].is_folder());
        assert_eq!(list.bar()[1].label(), "Next");
        assert_eq!(list.roots()[1].children()[0].label(), "Other link");
        let encoded = list.encode_toml();
        assert_eq!(Bookmarks::decode_toml(&encoded, None).unwrap(), list);
        let replacement = Bookmarks::decode_toml(&encoded, Some(&list)).unwrap();
        assert!(replacement.get(list.bar()[0].id).is_none());
        assert_eq!(replacement.encode_toml(), encoded);
    }

    #[test]
    fn malformed_documents_are_not_silently_truncated() {
        for text in [
            "version = 2",
            "bars = []",
            "[[bar]]\ntitle = 'missing'\nurl = 1",
            "[[bar]]\ntitle = 'link'\nurl = 'https://example.com'\nchildren = []",
            "[[bar]]\ntitle = 'bad icon'\nfavicon = { width = 1, height = 1, rgba = '€00000' }",
        ] {
            assert!(Bookmarks::decode_toml(text, None).is_err());
        }
        assert!(Bookmarks::decode_toml("", None).unwrap().bar().is_empty());
    }
}
