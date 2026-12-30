// SPDX-License-Identifier: GPL-3.0-only

//! Each source is one atomically replaced file: a bounded JSON header and prepared UTF-8 rules.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use elaris_core::settings::MAX_CONTENT_BLOCKER_LIST_BYTES;
use serde::{Deserialize, Serialize};

use super::{List, MAX_CUSTOM_LISTS, download};

const MAX_PROFILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_HEADER: u64 = 16 * 1024;
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Serialize, Deserialize)]
struct Header {
    name: String,
    subscription: bool,
    bytes: u64,
    skipped: usize,
}

pub(super) fn path(root: &Path, list: &List) -> PathBuf {
    root.join(format!("{}.rules", list.identifier))
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(super) fn custom(root: &Path) -> io::Result<Vec<List>> {
    let entries = match fs::read_dir(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut result = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(id) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".rules"))
        else {
            continue;
        };
        if !id.starts_with("list-") || !valid_id(id) {
            continue;
        }
        let Ok((header, _)) = open(&path) else {
            continue;
        };
        let url = if header.subscription {
            let Ok(url) = download::subscription_url(&header.name) else {
                continue;
            };
            Some(url)
        } else {
            None
        };
        result.push(List {
            identifier: id.to_owned(),
            name: header.name,
            url,
        });
        if result.len() == MAX_CUSTOM_LISTS {
            break;
        }
    }
    result.sort_by(|a, b| a.identifier.cmp(&b.identifier));
    Ok(result)
}

fn open(path: &Path) -> io::Result<(Header, BufReader<File>)> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    reader
        .by_ref()
        .take(MAX_HEADER)
        .read_until(b'\n', &mut line)?;
    let header: Header = serde_json::from_slice(&line)?;
    if !line.ends_with(b"\n")
        || header.bytes > MAX_CONTENT_BLOCKER_LIST_BYTES
        || header.skipped > MAX_CONTENT_BLOCKER_LIST_BYTES as usize
        || reader.get_ref().metadata()?.len() != line.len() as u64 + header.bytes
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((header, reader))
}

pub(super) fn append(root: &Path, list: &List, rules: &mut String) -> io::Result<usize> {
    let (header, reader) = open(&path(root, list))?;
    let start = rules.len();
    if start as u64 + header.bytes > MAX_PROFILE_BYTES || header.bytes == 0 {
        return Ok(0);
    }
    if reader.take(header.bytes).read_to_string(rules).is_err()
        || (rules.len() - start) as u64 != header.bytes
        || rules[start..].contains('\0')
    {
        rules.truncate(start);
        return Err(io::ErrorKind::InvalidData.into());
    }
    if !rules.ends_with('\n') {
        rules.push('\n');
    }
    Ok(header.skipped)
}

pub(super) fn fresh(root: &Path, list: &List) -> bool {
    let Ok((header, reader)) = open(&path(root, list)) else {
        return false;
    };
    header.bytes > 0
        && reader
            .get_ref()
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age < UPDATE_INTERVAL)
}

pub(super) fn save(
    root: &Path,
    list: &List,
    rules: &str,
    skipped: usize,
    modified: Option<SystemTime>,
) -> Result<(), String> {
    let bytes = rules.len() as u64;
    if bytes > MAX_CONTENT_BLOCKER_LIST_BYTES || rules.contains('\0') {
        return Err("Filter lists must not exceed 64 MiB or contain NUL characters.".into());
    }
    if list.name.len() >= MAX_HEADER as usize || list.name.contains('\0') {
        return Err("Invalid filter list name.".into());
    }
    let mut header = serde_json::to_vec(&Header {
        name: list.name.clone(),
        subscription: list.url.is_some(),
        bytes,
        skipped,
    })
    .map_err(|error| error.to_string())?;
    header.push(b'\n');
    if header.len() > MAX_HEADER as usize {
        return Err("Filter list name is too long.".into());
    }
    let dest = path(root, list);
    let write = || -> io::Result<()> {
        let mut total = bytes + header.len() as u64;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if path != dest && path.extension().is_some_and(|ext| ext == "rules") {
                total = total.saturating_add(entry.metadata()?.len());
                if total > MAX_PROFILE_BYTES {
                    return Err(io::Error::other(
                        "Saved filter lists can use up to 128 MiB across Spaces that share history.",
                    ));
                }
            }
        }
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&header)?;
        file.write_all(rules.as_bytes())?;
        if let Some(modified) = modified {
            file.as_file().set_modified(modified)?;
        }
        file.as_file().sync_all()?;
        file.persist(dest)?;
        Ok(())
    };
    write().map_err(|error| error.to_string())
}
