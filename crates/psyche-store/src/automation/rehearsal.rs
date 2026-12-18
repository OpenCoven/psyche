//! Immutable, opt-in observations of a rehearsal. The original automation
//! ledger still owns every reservation and terminal. The runtime authenticates
//! the signed key, checker, owner and typed sample before using this adjunct.
use super::{Association, Error, LEDGER, Result, find, reader, writer};
use psyche_core::{
    contracts::strict_json,
    digest::{Sha256Digest as Hash, canonical_bytes},
};
use rusqlite::{Connection, TransactionBehavior, params};
use std::path::Path;

const DB: &str = "automation-rehearsal.sqlite3";
const SCHEMA: &[&str] = &[
    "CREATE TABLE captures(execution TEXT PRIMARY KEY NOT NULL, packet TEXT NOT NULL UNIQUE, pin TEXT NOT NULL, embodiment TEXT NOT NULL, attempt TEXT NOT NULL UNIQUE, body BLOB NOT NULL UNIQUE CHECK(length(body) BETWEEN 1 AND 4096)) STRICT",
    "CREATE TRIGGER captures_delete BEFORE DELETE ON captures BEGIN SELECT RAISE(ABORT,'immutable observation'); END",
    "CREATE TRIGGER captures_update BEFORE UPDATE ON captures BEGIN SELECT RAISE(ABORT,'immutable observation'); END",
    "CREATE TABLE seals(execution TEXT PRIMARY KEY NOT NULL REFERENCES captures(execution), terminal TEXT NOT NULL UNIQUE, fingerprint TEXT NOT NULL UNIQUE) STRICT",
    "CREATE TRIGGER seals_delete BEFORE DELETE ON seals BEGIN SELECT RAISE(ABORT,'immutable seal'); END",
    "CREATE TRIGGER seals_update BEFORE UPDATE ON seals BEGIN SELECT RAISE(ABORT,'immutable seal'); END",
];

/// Fingerprint of the complete comparison input at the original settlement.
#[derive(Debug, PartialEq, Eq)]
pub struct Seal {
    /// Exact canonical terminal.
    pub terminal: Hash,
    /// The owner's retained attempt commitment.
    pub fingerprint: Hash,
}

/// Record that still needs independent runtime verification.
pub struct Capture {
    /// Host attempt, unique even if its sample changes under a second invocation.
    pub attempt: Hash,
    /// Signed commitment's preimage containing only typed pins and counters.
    pub body: Vec<u8>,
    /// Full per-attempt familiar binding supplied independently by the owner.
    pub embodiment: Hash,
    /// Missing until the separately verified checker terminal was retained.
    pub seal: Option<Seal>,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture").finish_non_exhaustive()
    }
}

/// Key for the producer to sign before checker dispatch. The preimage must
/// include a unique rehearsal attempt, accepted agreement and measured sample.
pub fn invocation(body: &[u8]) -> Result<String> {
    if body.is_empty() || body.len() > 4096 {
        return Err(Error::Conflict);
    }
    let parsed = strict_json(body).map_err(|_| Error::Conflict)?;
    if parsed.as_object().is_none_or(|o| o.is_empty())
        || canonical_bytes(&parsed).map_err(|_| Error::Conflict)? != body
    {
        return Err(Error::Conflict);
    }
    Ok(format!(
        "dispatch:rehearsal:{}",
        Hash::from_raw_bytes(body).as_str()
    ))
}

// Hold the parent writer lock until the observation transaction commits.
// A WAL read snapshot alone could race closure of the reservation.
fn with_parent<T>(
    dir: &Path,
    execution: &str,
    a: &Association<'_>,
    terminal: Option<&Hash>,
    op: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let path = dir.join("automation.sqlite3");
    if reader(&path, LEDGER)?.is_none() {
        return Err(Error::Conflict);
    }
    let mut db = writer(&path, LEDGER)?;
    let guard = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let parent = find(&guard, a)?.ok_or(Error::Conflict)?;
    if parent.execution != execution
        || parent.original_pin != a.pin
        || parent.continuation.is_some()
        || parent.receipt.as_deref().map(Hash::from_raw_bytes).as_ref() != terminal
    {
        return Err(Error::Conflict);
    }
    op()
}

fn capture(db: &Connection, execution: &str, a: &Association<'_>) -> Result<Option<Capture>> {
    let mut query = db.prepare(
        "SELECT packet,pin,embodiment,body,terminal,fingerprint,attempt
         FROM captures LEFT JOIN seals USING(execution) WHERE execution=?",
    )?;
    let mut rows = query.query([execution])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let pin = |index| {
        Hash::parse(row.get_ref(index)?.as_str().map_err(|_| Error::Storage)?)
            .map_err(|_| Error::Storage)
    };
    let body = row.get_ref(3)?.as_blob().map_err(|_| Error::Storage)?;
    if pin(0)? != Hash::from_raw_bytes(a.packet)
        || pin(1)? != Hash::from_raw_bytes(a.pin)
        || invocation(body)? != a.invocation
    {
        return Err(Error::Conflict);
    }
    let seal = if matches!(
        (row.get_ref(4)?, row.get_ref(5)?),
        (
            rusqlite::types::ValueRef::Null,
            rusqlite::types::ValueRef::Null
        )
    ) {
        None
    } else {
        Some(Seal {
            terminal: pin(4)?,
            fingerprint: pin(5)?,
        })
    };
    Ok(Some(Capture {
        attempt: pin(6)?,
        body: body.to_vec(),
        embodiment: pin(2)?,
        seal,
    }))
}

/// Retain the owner's exact observation under an open reservation. A missing
/// registration cannot be synthesized after a terminal has been accepted.
pub fn record(
    dir: &Path,
    execution: &str,
    a: &Association<'_>,
    embodiment: &Hash,
    attempt: &Hash,
    body: &[u8],
) -> Result<()> {
    if invocation(body)? != a.invocation {
        return Err(Error::Conflict);
    }
    with_parent(dir, execution, a, None, || {
        let mut db = writer(&dir.join(DB), SCHEMA)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match capture(&tx, execution, a)? {
            Some(c)
                if c.body == body
                    && c.embodiment == *embodiment
                    && c.attempt == *attempt
                    && c.seal.is_none() => {}
            Some(_) => return Err(Error::Conflict),
            None => {
                tx.execute(
                    "INSERT INTO captures VALUES(?,?,?,?,?,?)",
                    params![
                        execution,
                        Hash::from_raw_bytes(a.packet).as_str(),
                        Hash::from_raw_bytes(a.pin).as_str(),
                        embodiment.as_str(),
                        attempt.as_str(),
                        body
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

/// Seal one existing observation against its actual settled parent, once.
/// An acknowledgement retry can repeat the same commitment only.
pub fn seal(dir: &Path, execution: &str, a: &Association<'_>, expected: &Seal) -> Result<()> {
    with_parent(dir, execution, a, Some(&expected.terminal), || {
        let path = dir.join(DB);
        if reader(&path, SCHEMA)?.is_none() {
            return Err(Error::Conflict);
        }
        let mut db = writer(&path, SCHEMA)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let observed = capture(&tx, execution, a)?.ok_or(Error::Conflict)?;
        match observed.seal {
            Some(seal) if seal == *expected => {}
            Some(_) => return Err(Error::Conflict),
            None => {
                tx.execute(
                    "INSERT INTO seals VALUES(?,?,?)",
                    params![
                        execution,
                        expected.terminal.as_str(),
                        expected.fingerprint.as_str()
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

/// Read an optional historical observation. Missing storage never creates a
/// ledger and no value, including a sealed record, authorizes execution.
pub fn lookup(dir: &Path, execution: &str, a: &Association<'_>) -> Result<Option<Capture>> {
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(None);
    };
    let Some(record) = capture(&db, execution, a)? else {
        return Ok(None);
    };
    let parent = super::lookup(dir, a)?.ok_or(Error::Conflict)?;
    if parent.execution != execution
        || parent.original_pin != a.pin
        || parent.continuation.is_some()
        || record.seal.as_ref().is_some_and(|s| {
            parent.receipt.as_deref().map(Hash::from_raw_bytes).as_ref() != Some(&s.terminal)
        })
    {
        return Err(Error::Conflict);
    }
    Ok(Some(record))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn terminal_cannot_race_an_open_parent_observation() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().canonicalize().unwrap().join("data");
        let a = Association {
            producer: "producer",
            invocation: "test",
            attempt: "attempt",
            packet: b"packet",
            pin: b"pin",
        };
        let id = crate::automation::reserve(&dir, &a, b"permit", |_| true)
            .unwrap()
            .execution;
        let peer = Connection::open(dir.join("automation.sqlite3")).unwrap();
        peer.busy_timeout(std::time::Duration::ZERO).unwrap();
        with_parent(&dir, &id, &a, None, || {
            let claim = peer.execute_batch("BEGIN IMMEDIATE").unwrap_err();
            assert_eq!(
                claim.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            Ok(())
        })
        .unwrap();
        crate::automation::retain(&dir, &a, &id, b"terminal").unwrap();
        assert!(with_parent(&dir, &id, &a, None, || Ok(())).is_err());
    }
}
