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

fn receipt(entry: &serde_json::Value) -> Result<Option<Hash>> {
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
            || receipt(&parsed)?.as_ref().map(Hash::as_str)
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
    let id = receipt(&psyche_core::contracts::strict_json(body).map_err(|_| Error::Storage)?)?;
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
    #[cfg(test)]
    tests::fault("before");
    tx.commit()?;
    #[cfg(test)]
    tests::fault("after");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use psyche_core::{contracts::RecordKind, digest::canonical_bytes, id::RecordId};
    use serde_json::json;
    use std::{env, process::Command};

    const STEPS: [&str; 14] = [
        "open",
        "propose",
        "reserve",
        "measure",
        "admit_review",
        "review",
        "propose",
        "reserve",
        "measure",
        "admit_review",
        "review",
        "accept",
        "receipt",
        "acknowledge",
    ];

    pub(super) fn fault(boundary: &str) {
        if env::var("PSYCHE_TEST_REPAIR_EXIT").as_deref() == Ok(boundary) {
            std::process::exit(71);
        }
    }

    // The cache stores opaque evidence. Actor and state validation run in
    // the separate signed CLI suite. Exercise both sides of its only commit.
    fn sample(end: usize) -> (Hash, Vec<Vec<u8>>, Checked) {
        let pin = Hash::from_raw_bytes(b"subject");
        let execution = Hash::from_raw_bytes(b"execution");
        let attempt =
            RecordId::parse(RecordKind::Attempt, "att_00000000000000000000000001").unwrap();
        let rows: Vec<_> = STEPS[..end]
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                let mut body = json!({"kind":kind,"position":index});
                if index == 0 {
                    body["terms"] = json!({"execution":execution,"attempt":attempt});
                }
                if *kind == "receipt" {
                    body["receipt"] = json!(Hash::from_raw_bytes(b"receipt"));
                }
                canonical_bytes(&json!({"body":body})).unwrap()
            })
            .collect();
        let tip = Hash::from_raw_bytes(rows.last().unwrap());
        (
            pin,
            rows,
            Checked {
                execution,
                attempt,
                tip,
                view: json!(null),
            },
        )
    }

    #[test]
    fn every_observation_is_atomic_across_process_exit() {
        if let Some(dir) = env::var_os("PSYCHE_TEST_REPAIR_DIR") {
            let n = env::var("PSYCHE_TEST_REPAIR_ROW").unwrap().parse().unwrap();
            let (pin, rows, checked) = sample(n);
            append(Path::new(&dir), &pin, &rows, &checked).unwrap();
            panic!("fault was not reached");
        }
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("data");
        for n in 1..=STEPS.len() {
            let (pin, rows, checked) = sample(n);
            for boundary in ["before", "after"] {
                let status=Command::new(env::current_exe().unwrap())
                    .args(["--exact","automation::repair::tests::every_observation_is_atomic_across_process_exit"])
                    .env("PSYCHE_TEST_REPAIR_DIR",&dir)
                    .env("PSYCHE_TEST_REPAIR_ROW",n.to_string())
                    .env("PSYCHE_TEST_REPAIR_EXIT",boundary)
                    .status().unwrap();
                assert_eq!(status.code(), Some(71), "{boundary} {n}");
                let len = if boundary == "before" { n - 1 } else { n };
                assert_eq!(snapshot(&dir, &pin).unwrap(), rows[..len]);
            }
            append(&dir, &pin, &rows, &checked).unwrap();
            assert_eq!(snapshot(&dir, &pin).unwrap(), rows);
        }
    }
}
