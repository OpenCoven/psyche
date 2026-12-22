//! Local signed evidence cache. No reservation, execution or settlement authority.
use super::{Error, Result, reader, writer};
use psyche_core::{
    digest::Sha256Digest as Hash,
    repair::{Checked, LIMIT},
};
use rusqlite::{Connection, TransactionBehavior, params};
use std::path::Path;

const FILE: &str = "repair-observations.sqlite3";
const SCHEMA: &[&str] = &[
    "CREATE TABLE observations(subject TEXT NOT NULL,position INTEGER NOT NULL,execution TEXT NOT NULL,attempt TEXT NOT NULL,receipt TEXT UNIQUE,body BLOB NOT NULL CHECK(length(body) BETWEEN 1 AND 16384),PRIMARY KEY(subject,position),UNIQUE(execution,position),UNIQUE(attempt,position)) STRICT",
    "CREATE TRIGGER observations_delete BEFORE DELETE ON observations BEGIN SELECT RAISE(ABORT,'immutable observation'); END",
    "CREATE TRIGGER observations_update BEFORE UPDATE ON observations BEGIN SELECT RAISE(ABORT,'immutable observation'); END",
];

fn receipt(raw: &[u8]) -> Result<Option<Hash>> {
    let entry = psyche_core::contracts::strict_json(raw).map_err(|_| Error::Storage)?;
    if entry["body"]["kind"] == "receipt" {
        return Hash::parse(entry["body"]["receipt"].as_str().ok_or(Error::Storage)?)
            .map(Some)
            .map_err(|_| Error::Storage);
    }
    Ok(None)
}

fn read(db: &Connection, pin: &Hash) -> Result<Vec<Vec<u8>>> {
    let mut stmt = db.prepare(
        "SELECT position,body,execution,attempt,receipt FROM observations WHERE subject=? ORDER BY position LIMIT 65",
    )?;
    let mut rows = stmt.query([pin.as_str()])?;
    let mut records = Vec::new();
    let mut association = None;
    while let Some(row) = rows.next()? {
        if records.len() >= LIMIT || row.get::<_, i64>(0)? != records.len() as i64 {
            return Err(Error::Storage);
        }
        let value = row.get_ref(1)?.as_blob().map_err(|_| Error::Storage)?;
        if value.len() > 16384 {
            return Err(Error::Storage);
        }
        // The columns enforce uniqueness. Never accept an index claim
        // detached from the signed bytes that introduced it.
        let parsed = psyche_core::contracts::strict_json(value).map_err(|_| Error::Storage)?;
        let body = &parsed["body"];
        if records.is_empty() {
            let terms = &body["terms"];
            association = Some((terms["execution"].clone(), terms["attempt"].clone()));
        }
        let (execution, attempt) = association.as_ref().ok_or(Error::Storage)?;
        if execution.as_str() != Some(row.get_ref(2)?.as_str().map_err(|_| Error::Storage)?)
            || attempt.as_str() != Some(row.get_ref(3)?.as_str().map_err(|_| Error::Storage)?)
            || receipt(value)?.as_ref().map(Hash::as_str)
                != row.get::<_, Option<String>>(4)?.as_deref()
        {
            return Err(Error::Storage);
        }
        records.push(value.to_vec());
    }
    Ok(records)
}

/// One ordered snapshot. Callers must reauthenticate every row and check the expected tip.
pub fn snapshot(dir: &Path, pin: &Hash) -> Result<Vec<Vec<u8>>> {
    match reader(&dir.join(FILE), SCHEMA)? {
        Some(db) => read(&db, pin),
        None => Ok(Vec::new()),
    }
}

/// Commit exactly one checked extension. Compare the complete validated prefix
/// under the write lock. Concurrent identical extensions are idempotent.
pub fn append(dir: &Path, pin: &Hash, records: &[Vec<u8>], checked: &Checked) -> Result<()> {
    let (body, prefix) = records.split_last().ok_or(Error::Conflict)?;
    if records.len() > LIMIT || Hash::from_raw_bytes(body) != checked.tip {
        return Err(Error::Conflict);
    }
    let mut db = writer(&dir.join(FILE), SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, pin)?;
    if current == records {
        return Ok(());
    }
    if current != prefix {
        return Err(Error::Conflict);
    }
    let id = receipt(body)?;
    let changed = tx.execute(
        "INSERT INTO observations(subject,position,execution,attempt,receipt,body)
         VALUES(?,?,?,?,?,?) ON CONFLICT DO NOTHING",
        params![
            pin.as_str(),
            prefix.len() as i64,
            checked.execution.as_str(),
            checked.attempt.as_str(),
            id.as_ref().map(Hash::as_str),
            body
        ],
    )?;
    if changed != 1 {
        return Err(Error::Conflict);
    }
    tx.commit()?;
    Ok(())
}
