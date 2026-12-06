//! Per-worker entry evidence for one authenticated two-lane automation reservation.

use super::{Association, Error, Result, reader, writer};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::Path;

const CLAIMS: &str = "CREATE TABLE claims (execution TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('digest','verifier')), enrollment BLOB NOT NULL, producer TEXT NOT NULL, invocation TEXT NOT NULL, attempt TEXT NOT NULL, packet BLOB NOT NULL, PRIMARY KEY(execution,role), UNIQUE(execution,enrollment), UNIQUE(producer,invocation,role), UNIQUE(producer,attempt,role)) STRICT";
const ENTRIES: &str = "CREATE TABLE entries (execution TEXT NOT NULL, role TEXT NOT NULL, observation BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES claims(execution,role)) STRICT";
const RESULTS: &str = "CREATE TABLE results (execution TEXT NOT NULL, role TEXT NOT NULL, result BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT";
const SCHEMA: &[&str] = &[CLAIMS, ENTRIES, RESULTS];
const DB: &str = "automation-pair-host.sqlite3";
const MAX_EVIDENCE: usize = 16 * 1024;

/// The two roles in dependency order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Consumes the exact signed input and its inherited read grant.
    Digest,
    /// Consumes the first retained result with no external grant.
    Verifier,
}

impl Role {
    fn key(self) -> &'static str {
        match self {
            Self::Digest => "digest",
            Self::Verifier => "verifier",
        }
    }
}

/// A worker whose enrollment was authenticated by the runtime against the original assignment.
#[derive(Clone, Copy, Debug)]
pub struct Worker<'a> {
    /// Assigned role.
    pub role: Role,
    /// Immutable canonical worker enrollment, including its effective grant commitment.
    pub enrollment: &'a [u8],
}

/// Retained observations for a claimed worker. A missing entry or result leaves that phase unresolved.
#[derive(Debug)]
pub struct Evidence {
    /// The actual worker's entry acknowledgement once it has been observed and committed.
    pub entry: Option<Vec<u8>>,
    /// The immutable correlated worker response once verified and committed.
    pub result: Option<Vec<u8>>,
}

fn find(
    db: &Connection,
    execution: &str,
    association: &Association<'_>,
    worker: Worker<'_>,
) -> Result<Option<Evidence>> {
    let mut stmt = db.prepare(
        "SELECT execution,enrollment,producer,invocation,attempt,packet,observation,result
         FROM claims LEFT JOIN entries USING(execution,role) LEFT JOIN results USING(execution,role)
         WHERE role=? AND (execution=? OR (producer=? AND (invocation=? OR attempt=?)))",
    )?;
    let mut rows = stmt.query(params![
        worker.role.key(),
        execution,
        association.producer,
        association.invocation,
        association.attempt
    ])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    if row.get_ref(0)?.as_str().ok() != Some(execution)
        || row.get_ref(1)?.as_blob().ok() != Some(worker.enrollment)
        || row.get_ref(2)?.as_str().ok() != Some(association.producer)
        || row.get_ref(3)?.as_str().ok() != Some(association.invocation)
        || row.get_ref(4)?.as_str().ok() != Some(association.attempt)
        || row.get_ref(5)?.as_blob().ok() != Some(association.packet)
    {
        return Err(Error::Conflict);
    }
    let evidence = Evidence {
        entry: row.get(6)?,
        result: row.get(7)?,
    };
    if rows.next()?.is_some() || (evidence.entry.is_none() && evidence.result.is_some()) {
        return Err(Error::Conflict);
    }
    Ok(Some(evidence))
}

/// Reads the exact worker evidence without creating a store or authorizing a launch.
pub fn lookup(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    worker: Worker<'_>,
) -> Result<Option<Evidence>> {
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(None);
    };
    find(&db, execution, association, worker)
}

/// The one committed opportunity to start a worker. Losing it leaves the claim indeterminate.
#[derive(Debug)]
pub struct Claim {
    db: Connection,
    execution: String,
    role: Role,
}

/// Reserves a single worker under the original reservation and a live grant. The verifier also
/// requires the exact retained predecessor bytes. The caller verifies enrollment and result
/// authenticity before using this interface.
pub fn reserve(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    worker: Worker<'_>,
    predecessor: Option<&[u8]>,
    fresh: impl FnOnce() -> bool,
) -> Result<Claim> {
    if !bounded(worker.enrollment) {
        return Err(Error::Conflict);
    }
    let parent = super::lookup(dir, association)?.ok_or(Error::Conflict)?;
    if parent.execution != execution
        || parent.receipt.is_some()
        || parent.continuation.is_some()
        || parent.original_pin != association.pin
    {
        return Err(Error::Conflict);
    }

    let mut db = writer(&dir.join(DB), SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if find(&tx, execution, association, worker)?.is_some() {
        return Err(Error::Conflict);
    }
    match (worker.role, predecessor) {
        (Role::Digest, None) => {}
        (Role::Verifier, Some(expected)) if bounded(expected) => {
            let first = tx.query_row(
                "SELECT enrollment,result FROM claims JOIN results USING(execution,role)
                 WHERE execution=? AND role='digest' AND producer=? AND invocation=? AND attempt=? AND packet=?",
                params![execution, association.producer, association.invocation, association.attempt, association.packet],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?)),
            ).optional()?;
            let Some((enrollment, original)) = first else {
                return Err(Error::Conflict);
            };
            if enrollment == worker.enrollment || original != expected {
                return Err(Error::Conflict);
            }
        }
        _ => return Err(Error::Conflict),
    }
    if !fresh() {
        return Err(Error::Expired);
    }
    tx.execute(
        "INSERT INTO claims (execution,role,enrollment,producer,invocation,attempt,packet)
         VALUES (?,?,?,?,?,?,?)",
        params![
            execution,
            worker.role.key(),
            worker.enrollment,
            association.producer,
            association.invocation,
            association.attempt,
            association.packet
        ],
    )?;
    tx.commit()?;
    Ok(Claim {
        db,
        execution: execution.to_owned(),
        role: worker.role,
    })
}

/// A worker whose entry was observed. The only caller allowed to retain its verified response.
#[derive(Debug)]
pub struct Entered(Claim);

impl Claim {
    /// Records the acknowledgement from the actual worker before sending its input.
    pub fn observe_entry(self, observation: &[u8]) -> Result<Entered> {
        if !bounded(observation) {
            return Err(Error::Conflict);
        }
        self.db.execute(
            "INSERT INTO entries VALUES (?,?,?)",
            params![self.execution, self.role.key(), observation],
        )?;
        Ok(Entered(self))
    }
}

impl Entered {
    /// Retains the validated response from this worker exactly once.
    pub fn retain(self, result: &[u8]) -> Result<()> {
        if !bounded(result) {
            return Err(Error::Conflict);
        }
        let claim = self.0;
        claim.db.execute(
            "INSERT INTO results VALUES (?,?,?)",
            params![claim.execution, claim.role.key(), result],
        )?;
        Ok(())
    }
}

fn bounded(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_EVIDENCE
}

/// Physical entries independently observed by the host, in digest and verifier order.
pub fn counts(dir: &Path) -> Result<[u64; 2]> {
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok([0, 0]);
    };
    let [digest, verifier]: [i64; 2] = db.query_row(
        "SELECT COUNT(CASE role WHEN 'digest' THEN 1 END),
                COUNT(CASE role WHEN 'verifier' THEN 1 END) FROM entries",
        [],
        |row| Ok([row.get(0)?, row.get(1)?]),
    )?;
    Ok([
        u64::try_from(digest).map_err(|_| Error::Storage)?,
        u64::try_from(verifier).map_err(|_| Error::Storage)?,
    ])
}
