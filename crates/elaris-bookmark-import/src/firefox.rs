// SPDX-License-Identifier: GPL-3.0-only

//! Firefox's `places.sqlite`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::{Error, Import, Node};

const FOLDER: i64 = 2;
const LINK: i64 = 1;
const MAX_DEPTH: usize = 32;

struct Row {
    id: i64,
    kind: i64,
    title: String,
    url: Option<String>,
    added: u64,
    guid: String,
}

pub(crate) fn read(path: &Path) -> Result<Import, Error> {
    // Firefox keeps the database locked while it runs, so read a copy beside its write-ahead log.
    let scratch = tempfile::tempdir().map_err(Error::invalid)?;
    let copy = scratch.path().join("places.sqlite");
    fs::copy(path, &copy).map_err(Error::invalid)?;
    let wal = path.with_extension("sqlite-wal");
    if wal.is_file() {
        fs::copy(&wal, scratch.path().join("places.sqlite-wal")).map_err(Error::invalid)?;
    }
    let database = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(Error::invalid)?;
    query(&database).map_err(Error::invalid)
}

pub(crate) fn query(database: &Connection) -> rusqlite::Result<Import> {
    let mut statement = database.prepare(
        "SELECT b.id, b.type, COALESCE(b.title, ''), p.url, COALESCE(b.dateAdded, 0), b.guid, b.parent
         FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk
         WHERE b.type IN (1, 2) ORDER BY b.parent, b.position",
    )?;
    let mut rows: HashMap<i64, Vec<Row>> = HashMap::new();
    let mut guids = HashMap::new();
    let mapped = statement.query_map([], |row| {
        let micros: i64 = row.get(4)?;
        Ok((
            row.get::<_, i64>(6)?,
            Row {
                id: row.get(0)?,
                kind: row.get(1)?,
                title: row.get(2)?,
                url: row.get(3)?,
                added: u64::try_from(micros / 1_000_000).unwrap_or(0),
                guid: row.get(5)?,
            },
        ))
    })?;
    for entry in mapped {
        let (parent, row) = entry?;
        guids.insert(row.guid.clone(), row.id);
        rows.entry(parent).or_default().push(row);
    }
    let build = |guid: &str| {
        guids
            .get(guid)
            .map(|id| children(&rows, *id, 0))
            .unwrap_or_default()
    };
    let mut other = build("menu________");
    other.extend(build("unfiled_____"));
    let mobile = build("mobile______");
    if !mobile.is_empty() {
        other.push(Node::folder("Mobile Bookmarks", 0, mobile));
    }
    Ok(Import {
        bar: build("toolbar_____"),
        other,
    })
}

fn children(rows: &HashMap<i64, Vec<Row>>, parent: i64, depth: usize) -> Vec<Node> {
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    rows.get(&parent)
        .into_iter()
        .flatten()
        .filter_map(|row| match (row.kind, &row.url) {
            // Smart folders such as Recent Tags are `place:` queries, not pages.
            (LINK, Some(url)) if !url.starts_with("place:") => {
                Some(Node::link(&row.title, url, row.added))
            }
            (FOLDER, _) => Some(Node::folder(
                &row.title,
                row.added,
                children(rows, row.id, depth + 1),
            )),
            _ => None,
        })
        .collect()
}
