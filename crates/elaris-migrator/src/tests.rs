// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn rename_key(document: &mut DocumentMut) -> Result<(), String> {
    let table = document["appearance"]
        .as_table_mut()
        .ok_or("appearance must be a table")?;
    if !table.contains_key("new")
        && let Some(old) = table.remove("old")
    {
        table.insert("new", old);
    }
    Ok(())
}

#[test]
fn config_migration_preserves_values_comments_and_custom_tables() {
    let source =
        "# Personal settings\n\n[appearance]\nold = 42 # keep me\n\n[custom]\nextra = 'mine'\n";
    let migrated = config_document(source, &[rename_key]).unwrap();
    let output = migrated.to_string();
    assert!(output.contains("# Personal settings"));
    assert!(output.contains("new = 42 # keep me"));
    assert!(output.contains("[custom]\nextra = 'mine'"));
    assert_eq!(
        config_document(&output, &[rename_key]).unwrap().to_string(),
        output
    );
}

#[test]
fn config_refuses_malformed_unknown_and_failed_upgrades() {
    for input in [
        "[bad",
        "[elaris_schema]\nconfig_version = 9",
        "[elaris_schema]\nconfig_version = 'one'",
    ] {
        assert!(config_document(input, &[rename_key]).is_err());
    }
    assert!(config_document("appearance = false", &[rename_key]).is_err());
}

#[test]
fn sqlite_migrates_all_steps_once_and_keeps_rows() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch("CREATE TABLE records (id INTEGER); INSERT INTO records VALUES (7);")
        .unwrap();
    let steps = [
        "CREATE TABLE IF NOT EXISTS records (id INTEGER);",
        "ALTER TABLE records ADD COLUMN title TEXT;",
    ];
    migrate_sqlite(&mut connection, &steps).unwrap();
    migrate_sqlite(&mut connection, &steps).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT id FROM records", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
            .unwrap(),
        2
    );
}

#[test]
fn sqlite_rolls_back_the_entire_upgrade_and_rejects_future_versions() {
    let mut connection = Connection::open_in_memory().unwrap();
    assert!(
        migrate_sqlite(
            &mut connection,
            &[
                "CREATE TABLE records(id);",
                "ALTER TABLE missing ADD COLUMN title;"
            ]
        )
        .is_err()
    );
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
            .unwrap(),
        0
    );
    assert!(connection.prepare("SELECT * FROM records").is_err());
    connection.pragma_update(None, "user_version", 10).unwrap();
    assert!(migrate_sqlite(&mut connection, &["CREATE TABLE records(id);"]).is_err());
    assert!(connection.prepare("SELECT * FROM records").is_err());
}
