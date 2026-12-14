//! Per-worker entry evidence for one authenticated two-lane automation reservation.

use super::{Association, Error, Result, reader, writer};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::Path;

const CLAIMS: &str = "CREATE TABLE claims (execution TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('digest','verifier')), enrollment BLOB NOT NULL, producer TEXT NOT NULL, invocation TEXT NOT NULL, attempt TEXT NOT NULL, packet BLOB NOT NULL, PRIMARY KEY(execution,role), UNIQUE(execution,enrollment), UNIQUE(producer,invocation,role), UNIQUE(producer,attempt,role)) STRICT";
const ENTRIES: &str = "CREATE TABLE entries (execution TEXT NOT NULL, role TEXT NOT NULL, observation BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES claims(execution,role)) STRICT";
const RESULTS: &str = "CREATE TABLE results (execution TEXT NOT NULL, role TEXT NOT NULL, result BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT";
pub(super) const SCHEMA: &[&str] = &[CLAIMS, ENTRIES, RESULTS];
// Version 2 (#99 row 15): a worker stopped by an authenticated producer stop. A termination and a
// result for the same worker exclude each other, so a result committed first always wins.
const TERMINATIONS: &str = "CREATE TABLE terminations (execution TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('digest','verifier')), assignment TEXT NOT NULL CHECK(length(assignment)=71 AND substr(assignment,1,7)='sha256:' AND substr(assignment,8) NOT GLOB '*[^0-9a-f]*'), observation BLOB NOT NULL, terminated_ms INTEGER NOT NULL CHECK(terminated_ms>=0), PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT";
const TERMINATIONS_AFTER_RESULT: &str = "CREATE TRIGGER terminations_after_result BEFORE INSERT ON terminations WHEN EXISTS (SELECT 1 FROM results WHERE execution=NEW.execution AND role=NEW.role) BEGIN SELECT RAISE(ABORT,'result_committed'); END";
const RESULTS_AFTER_TERMINATION: &str = "CREATE TRIGGER results_after_termination BEFORE INSERT ON results WHEN EXISTS (SELECT 1 FROM terminations WHERE execution=NEW.execution AND role=NEW.role) BEGIN SELECT RAISE(ABORT,'worker_terminated'); END";
/// The version 2 schema in `sqlite_schema` name order.
pub(super) const SCHEMA_V2: &[&str] = &[
    CLAIMS,
    ENTRIES,
    RESULTS,
    RESULTS_AFTER_TERMINATION,
    TERMINATIONS,
    TERMINATIONS_AFTER_RESULT,
];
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
    /// The host's termination of this worker under an authenticated producer stop.
    pub termination: Option<Termination>,
}

/// A worker the host terminated and reaped after verifying a producer stop for its exact assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Termination {
    /// The assignment digest named by the verified stop.
    pub assignment: String,
    /// The host's observation of the reaped worker's exit.
    pub observation: Vec<u8>,
    /// When the termination was committed, in Unix milliseconds.
    pub terminated_ms: i64,
}

fn find(
    db: &Connection,
    execution: &str,
    association: &Association<'_>,
    worker: Worker<'_>,
) -> Result<Option<Evidence>> {
    let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let mut stmt = db.prepare(if version >= 2 {
        "SELECT execution,enrollment,producer,invocation,attempt,packet,entries.observation,result,
                assignment,terminations.observation,terminated_ms
         FROM claims LEFT JOIN entries USING(execution,role) LEFT JOIN results USING(execution,role)
         LEFT JOIN terminations USING(execution,role)
         WHERE role=? AND (execution=? OR (producer=? AND (invocation=? OR attempt=?)))"
    } else {
        "SELECT execution,enrollment,producer,invocation,attempt,packet,observation,result,
                NULL,NULL,NULL
         FROM claims LEFT JOIN entries USING(execution,role) LEFT JOIN results USING(execution,role)
         WHERE role=? AND (execution=? OR (producer=? AND (invocation=? OR attempt=?)))"
    })?;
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
    let termination = match (
        row.get::<_, Option<String>>(8)?,
        row.get::<_, Option<Vec<u8>>>(9)?,
        row.get::<_, Option<i64>>(10)?,
    ) {
        (None, None, None) => None,
        (Some(assignment), Some(observation), Some(terminated_ms)) => Some(Termination {
            assignment,
            observation,
            terminated_ms,
        }),
        _ => return Err(Error::Storage),
    };
    let evidence = Evidence {
        entry: row.get(6)?,
        result: row.get(7)?,
        termination,
    };
    if rows.next()?.is_some()
        || (evidence.entry.is_none()
            && (evidence.result.is_some() || evidence.termination.is_some()))
        || (evidence.result.is_some() && evidence.termination.is_some())
    {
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

    /// Records, exactly once, that the host terminated and reaped this worker under a verified
    /// producer stop for `assignment`. Consumes the claim, so no result can be retained after it,
    /// and refuses if a result was already committed. Upgrades the ledger to version 2 in the same
    /// transaction on first use.
    pub fn terminate(self, assignment: &str, observation: &[u8], terminated_ms: i64) -> Result<()> {
        if !bounded(observation) {
            return Err(Error::Conflict);
        }
        let mut claim = self.0;
        let tx = claim
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))? == 1 {
            for stmt in [
                TERMINATIONS,
                TERMINATIONS_AFTER_RESULT,
                RESULTS_AFTER_TERMINATION,
            ] {
                tx.execute(stmt, [])?;
            }
            tx.pragma_update(None, "user_version", 2)?;
            super::validate(&tx, SCHEMA)?;
        }
        let result: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM results WHERE execution=? AND role=?",
                params![claim.execution, claim.role.key()],
                |row| row.get(0),
            )
            .optional()?;
        if result.is_some() {
            return Err(Error::Conflict);
        }
        tx.execute(
            "INSERT INTO terminations (execution,role,assignment,observation,terminated_ms)
             VALUES (?,?,?,?,?)",
            params![
                claim.execution,
                claim.role.key(),
                assignment,
                observation,
                terminated_ms
            ],
        )?;
        tx.commit()?;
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
