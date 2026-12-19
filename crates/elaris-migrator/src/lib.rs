// SPDX-License-Identifier: GPL-3.0-only

//! Forward-only migrations for Elaris-owned profile data.

use rusqlite::{Connection, TransactionBehavior};
use toml_edit::{DocumentMut, Item, Table, value};

/// One transition from a config version to the next, editing the existing TOML document.
pub type ConfigStep = fn(&mut DocumentMut) -> Result<(), String>;

const CONFIG_SCHEMA: &str = "elaris_schema";
const VERSION_KEY: &str = "config_version";

/// Loads and upgrades an editable configuration in memory. Unversioned files are version 1.
/// Each step advances by one version. The caller decides when to write the resulting document.
pub fn config_document(contents: &str, steps: &[ConfigStep]) -> Result<DocumentMut, String> {
    let mut document = contents
        .parse::<DocumentMut>()
        .map_err(|error| format!("malformed TOML: {error}"))?;
    let current = 1 + steps.len();
    let version = match document.get(CONFIG_SCHEMA) {
        Some(item) => item
            .as_table_like()
            .ok_or("[elaris_schema] must be a TOML table")?
            .get(VERSION_KEY),
        None => None,
    };
    let installed = match version {
        None => 1,
        Some(item) => item
            .as_integer()
            .and_then(|version| usize::try_from(version).ok())
            .filter(|version| *version != 0)
            .ok_or("[elaris_schema].config_version must be a positive integer")?,
    };
    if installed > current {
        return Err(format!(
            "configuration version {installed} is newer than supported version {current}"
        ));
    }
    let write_version = installed != current || version.is_none();
    for (index, step) in steps.iter().enumerate().skip(installed - 1) {
        step(&mut document).map_err(|error| {
            format!(
                "cannot migrate configuration to version {}: {error}",
                index + 2
            )
        })?;
    }
    if write_version {
        let schema = document
            .entry(CONFIG_SCHEMA)
            .or_insert(Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or("[elaris_schema] must be a TOML table")?;
        schema.insert(VERSION_KEY, value(current as i64));
    }
    Ok(document)
}

/// Applies Elaris-owned SQL steps under one write transaction. The first step is version 1.
/// Steps must not start or end transactions or change the version themselves.
pub fn migrate_sqlite(connection: &mut Connection, steps: &[&str]) -> rusqlite::Result<()> {
    fn version(connection: &Connection, current: i32) -> rusqlite::Result<i32> {
        let installed = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if !(0..=current).contains(&installed) {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                Some(format!(
                    "unsupported database version {installed} (supported: 0–{current})"
                )),
            ));
        }
        Ok(installed)
    }

    let current = steps.len() as i32;
    if version(connection, current)? == current {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another connection may have migrated between the initial read and taking the write lock.
    let installed = version(&transaction, current)?;
    for step in &steps[installed as usize..] {
        transaction.execute_batch(step)?;
    }
    if installed != current {
        transaction.pragma_update(None, "user_version", current)?;
    }
    transaction.commit()
}

/// Adopt unversioned files in place. Publish only a complete record, never
/// replace another writer's metadata, and validate the winner after a race.
pub fn adopt_initial_layout(
    root: &std::path::Path,
    create: impl FnOnce(&std::path::Path, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::{fs, io, io::Read};
    const V1: &[u8] = b"version = 1\nprofile = 1\ncontainer = 1\nspace = 1\n";
    let path = root.join("browsing-layout.toml");
    let metadata = match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match create(&path, V1) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                result => result?,
            }
            path.symlink_metadata()?
        }
        result => result?,
    };
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid or unsupported browsing-layout.toml. Restore the original file or open this profile with the version that created it.",
        )
    };
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options.open(&path)?;
    let matches = |current: &fs::Metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if current.nlink() != 1
                || current.dev() != metadata.dev()
                || current.ino() != metadata.ino()
            {
                return false;
            }
        }
        current.is_file() && current.len() == V1.len() as u64
    };
    if !matches(&metadata) || !matches(&file.metadata()?) {
        return Err(invalid());
    }
    let mut bytes = [0; V1.len()];
    file.read_exact(&mut bytes)?;
    if bytes != V1 || !matches(&path.symlink_metadata()?) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
