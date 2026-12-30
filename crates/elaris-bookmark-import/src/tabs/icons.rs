// SPDX-License-Identifier: GPL-3.0-only

//! Site icons from the `Favicons` database a Chromium profile keeps, read from a copy like its
//! history. A tab whose icon can't be read comes over without one.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use elaris_session::SessionFavicon;
use rusqlite::{Connection, Params, Statement};

use super::OpenTab;
use crate::history::open_copy;

/// The largest icon taken, in pixels a side. The session file holds every pixel.
const MAX_SIDE: u32 = 64;

/// Gives `tabs` the icons that the profiles in the Chromium folder `data` hold for them.
pub(super) fn add(tabs: &mut [OpenTab], data: &Path) {
    let mut databases: Vec<_> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .map(|profile| profile.path().join("Favicons"))
        .filter(|path| path.is_file())
        .collect();
    databases.sort();
    let copies: Vec<_> = databases
        .iter()
        .filter_map(|path| {
            let scratch = tempfile::tempdir().ok()?;
            Some((open_copy(path, scratch.path(), None).ok()?, scratch))
        })
        .collect();
    // The page's own icon in any profile comes before another page's of the same site. A
    // database this can't read leaves the tabs as they are.
    for whole_site in [false, true] {
        for (database, _) in &copies {
            let _ = read(tabs, database, whole_site);
        }
    }
}

fn read(tabs: &mut [OpenTab], database: &Connection, whole_site: bool) -> rusqlite::Result<()> {
    // Sharp on a Retina screen first, then the page nearest the site's front page.
    let query = |pages: &str| {
        database.prepare(&format!(
            "SELECT b.image_data FROM icon_mapping m
             JOIN favicon_bitmaps b ON b.icon_id = m.icon_id
             WHERE {pages} AND b.width BETWEEN 16 AND {MAX_SIDE}
             ORDER BY abs(b.width - 32), length(m.page_url), m.id LIMIT 4"
        ))
    };
    let mut page = query("m.page_url = ?1")?;
    let mut site = query("m.page_url >= ?1 AND m.page_url < ?2")?;
    let mut find = |address: &str| {
        if !whole_site {
            return icon(&mut page, [address]);
        }
        let origin = url::Url::parse(address)
            .ok()?
            .origin()
            .ascii_serialization();
        // `0` follows `/`, so these bounds hold every page of the site and nothing else.
        icon(&mut site, [format!("{origin}/"), format!("{origin}0")])
    };
    for tab in tabs {
        if tab.favicon.is_none() {
            tab.favicon = find(&tab.url);
        }
        if tab.pinned_favicon.is_none() {
            tab.pinned_favicon = tab.pinned_url.as_deref().and_then(&mut find);
        }
    }
    Ok(())
}

fn icon(statement: &mut Statement, pages: impl Params) -> Option<Arc<SessionFavicon>> {
    let rows = statement.query_map(pages, |row| row.get::<_, Vec<u8>>(0));
    rows.ok()?.flatten().find_map(|png| decode(&png))
}

fn decode(png: &[u8]) -> Option<Arc<SessionFavicon>> {
    let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let pixels = reader.decode().ok()?.into_rgba8();
    let (width, height) = pixels.dimensions();
    Some(Arc::new(SessionFavicon::new(
        width,
        height,
        pixels.into_raw(),
    )))
}
