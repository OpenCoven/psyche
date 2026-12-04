use rusqlite::{OptionalExtension, Transaction};

use crate::StoreError;

/// Latest SQLite schema version understood by this build.
pub const CURRENT_DATABASE_VERSION: u32 = 2;

const FOUNDATION_TABLES: [&str; 6] = [
    "schema_migrations",
    "canonical_records",
    "execution_binding_revisions",
    "transitions",
    "quarantine_records",
    "audit_events",
];

const FOUNDATION_SQL: &str = include_str!("../migrations/001_foundation.sql");
const TRANSITION_EVIDENCE_SQL: &str = include_str!("../migrations/002_transition_evidence.sql");

/// The column migration 2 adds, as SQLite records it after `ADD COLUMN`:
/// after the last column definition and before the table constraints.
const TRANSITION_EVIDENCE_ANCHOR: &str = "created_at TEXT NOT NULL,";
const TRANSITION_EVIDENCE_COLUMN: &str = "created_at TEXT NOT NULL, evidence_record_id TEXT,";

pub(super) fn apply_migration_sql(
    transaction: &Transaction<'_>,
    version: u32,
) -> Result<(), StoreError> {
    let sql = match version {
        1 => FOUNDATION_SQL,
        2 => TRANSITION_EVIDENCE_SQL,
        _ => return Err(StoreError::MigrationUnavailable { version }),
    };

    transaction.execute_batch(sql)?;
    transaction.execute(
        "
        INSERT INTO schema_migrations (version, applied_at)
        VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        ",
        [version],
    )?;
    Ok(())
}

pub(super) fn validate_current_schema(transaction: &Transaction<'_>) -> Result<(), StoreError> {
    validate_schema_at(transaction, CURRENT_DATABASE_VERSION)
}

/// Requires the exact schema and migration ledger of a known `version`, so
/// an older database is upgraded or read only when it is genuine.
pub(super) fn validate_schema_at(
    transaction: &Transaction<'_>,
    version: u32,
) -> Result<(), StoreError> {
    if version == 0 || version > CURRENT_DATABASE_VERSION {
        return Err(StoreError::DatabaseCorruption);
    }
    match schema_matches(transaction, version) {
        Ok(true) => Ok(()),
        Ok(false) | Err(_) => Err(StoreError::DatabaseCorruption),
    }
}

fn schema_matches(transaction: &Transaction<'_>, version: u32) -> rusqlite::Result<bool> {
    let user_version =
        transaction.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
    if user_version != version {
        return Ok(false);
    }

    if !persisted_objects_are_inert(transaction)? {
        return Ok(false);
    }

    for table in FOUNDATION_TABLES {
        let actual_sql = transaction
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1 AND tbl_name = ?1",
                [table],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(actual_sql) = actual_sql else {
            return Ok(false);
        };
        let Some(expected_sql) = table_sql_at(table, version) else {
            return Ok(false);
        };
        if normalize_sql(&actual_sql) != expected_sql {
            return Ok(false);
        }

        let mut index_statement = transaction.prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'index' AND tbl_name = ?1 ORDER BY name",
        )?;
        let indexes = index_statement
            .query_map([table], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if indexes != foundation_indexes(table) {
            return Ok(false);
        }
    }

    let mut statement =
        transaction.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
    let versions = statement
        .query_map([], |row| row.get::<_, u32>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(versions == (1..=version).collect::<Vec<_>>())
}

fn persisted_objects_are_inert(transaction: &Transaction<'_>) -> rusqlite::Result<bool> {
    let mut statement = transaction
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name")?;
    let objects = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;

    for object in objects {
        let (kind, name, table, sql) = object?;
        match kind.as_str() {
            "table" => {
                let Some(sql) = sql else {
                    return Ok(false);
                };
                if name != table || sql_is_virtual_table(&sql) {
                    return Ok(false);
                }
            }
            "index" => {
                if name == table {
                    return Ok(false);
                }
            }
            "trigger" | "view" => return Ok(false),
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn sql_is_virtual_table(sql: &str) -> bool {
    let mut tokens = sql.split_whitespace();
    tokens
        .next()
        .is_some_and(|token| token.eq_ignore_ascii_case("CREATE"))
        && tokens
            .next()
            .is_some_and(|token| token.eq_ignore_ascii_case("VIRTUAL"))
        && tokens
            .next()
            .is_some_and(|token| token.eq_ignore_ascii_case("TABLE"))
}

fn foundation_indexes(table: &str) -> &'static [&'static str] {
    match table {
        "canonical_records" => &[
            "sqlite_autoindex_canonical_records_1",
            "sqlite_autoindex_canonical_records_2",
        ],
        "execution_binding_revisions" => &[
            "sqlite_autoindex_execution_binding_revisions_1",
            "sqlite_autoindex_execution_binding_revisions_2",
        ],
        "transitions" => &["sqlite_autoindex_transitions_1"],
        "quarantine_records" => &["sqlite_autoindex_quarantine_records_1"],
        _ => &[],
    }
}

fn foundation_table_sql(table: &str) -> Option<&'static str> {
    let prefix = format!("CREATE TABLE {table} ");
    FOUNDATION_SQL
        .split(';')
        .map(str::trim)
        .find(|statement| statement.starts_with(&prefix))
}

/// A table's normalized SQL after every migration up to `version`.
fn table_sql_at(table: &str, version: u32) -> Option<String> {
    let foundation = normalize_sql(foundation_table_sql(table)?);
    if table != "transitions" || version < 2 {
        return Some(foundation);
    }
    (foundation.matches(TRANSITION_EVIDENCE_ANCHOR).count() == 1)
        .then(|| foundation.replace(TRANSITION_EVIDENCE_ANCHOR, TRANSITION_EVIDENCE_COLUMN))
}

fn normalize_sql(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}
