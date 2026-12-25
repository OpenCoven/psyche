//! Per-lane entry evidence for the roles of a bound role-catalog execution (#157).
//!
//! The pair host database names its two roles in a CHECK. This ledger holds a
//! lane for any role key, so the working roles need no change to that
//! database, which stays as it was.
//!
//! A lane is claimed only under the execution's original binding in the role
//! host store: the caller's admitted set must be byte for byte the bound one,
//! and it must assign the lane's role to exactly one worker. The first claim
//! of an execution commits that binding's pins with the catalog's separations
//! and dependencies, and every later claim must name the same pins.
//!
//! The store enforces two rules itself, for any writer:
//!
//! - **Separation of duty.** A trigger refuses a claim whose worker already
//!   holds a role separated from it in the execution.
//! - **Dependency.** A trigger refuses a claim until every role it depends on
//!   has a retained result. An entry needs its claim and a result needs its
//!   entry, so a dependent result cannot exist without its predecessor's.
//!
//! A claim is the one committed opportunity to start a worker. A claim with no
//! entry or no result stays unresolved and is never claimed again.

use std::collections::BTreeSet;
use std::path::Path;

use psyche_core::contracts::role::ResolvedCatalog;
use psyche_core::contracts::role::assignment::AdmittedAssignments;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use super::{Association, Error, Result, reader, role, writer};

const CLAIMS: &str = "CREATE TABLE claims (execution TEXT NOT NULL REFERENCES plans(execution), role TEXT NOT NULL CHECK(length(role) BETWEEN 1 AND 64 AND role GLOB '[a-z]*' AND role NOT GLOB '*[^a-z0-9_]*' AND role NOT GLOB '*__*' AND role NOT GLOB '*_'), worker TEXT NOT NULL CHECK(length(worker) BETWEEN 1 AND 128), enrollment BLOB NOT NULL, producer TEXT NOT NULL, invocation TEXT NOT NULL, attempt TEXT NOT NULL, packet BLOB NOT NULL, PRIMARY KEY(execution,role), UNIQUE(producer,invocation,role), UNIQUE(producer,attempt,role)) STRICT";
const DEPENDENT: &str = "CREATE TRIGGER claims_dependent BEFORE INSERT ON claims WHEN EXISTS (SELECT 1 FROM dependencies AS d WHERE d.execution = NEW.execution AND d.role = NEW.role AND NOT EXISTS (SELECT 1 FROM results AS r WHERE r.execution = NEW.execution AND r.role = d.needs)) BEGIN SELECT RAISE(ABORT, 'a dependency has no retained result'); END";
const SEPARATED: &str = "CREATE TRIGGER claims_separated BEFORE INSERT ON claims WHEN EXISTS (SELECT 1 FROM claims AS held JOIN separations AS s ON s.execution = NEW.execution AND ((s.role = NEW.role AND s.other = held.role) OR (s.other = NEW.role AND s.role = held.role)) WHERE held.execution = NEW.execution AND held.worker = NEW.worker) BEGIN SELECT RAISE(ABORT, 'separated roles share a worker'); END";
const DEPENDENCIES: &str = "CREATE TABLE dependencies (execution TEXT NOT NULL REFERENCES plans(execution), role TEXT NOT NULL, needs TEXT NOT NULL, PRIMARY KEY(execution,role,needs), CHECK(role <> needs)) STRICT";
const ENTRIES: &str = "CREATE TABLE entries (execution TEXT NOT NULL, role TEXT NOT NULL, observation BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES claims(execution,role)) STRICT";
const PLANS: &str = "CREATE TABLE plans (execution TEXT PRIMARY KEY NOT NULL, catalog TEXT NOT NULL, admitted TEXT NOT NULL) STRICT";
const RESULTS: &str = "CREATE TABLE results (execution TEXT NOT NULL, role TEXT NOT NULL, result BLOB NOT NULL, PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT";
const SEPARATIONS: &str = "CREATE TABLE separations (execution TEXT NOT NULL REFERENCES plans(execution), role TEXT NOT NULL, other TEXT NOT NULL, PRIMARY KEY(execution,role,other), CHECK(role < other)) STRICT";
/// In `sqlite_schema` name order, as the shared validator compares it.
const SCHEMA: &[&str] = &[
    CLAIMS,
    DEPENDENT,
    SEPARATED,
    DEPENDENCIES,
    ENTRIES,
    PLANS,
    RESULTS,
    SEPARATIONS,
];
const DB: &str = "automation-lane-host.sqlite3";
const MAX_EVIDENCE: usize = 16 * 1024;

/// A worker whose signed enrollment the runtime authenticated against the original assignment.
#[derive(Clone, Copy, Debug)]
pub struct Lane<'a> {
    /// The role key the bound admitted set assigns.
    pub role: &'a str,
    /// Immutable canonical worker enrollment, including its effective grant commitment.
    pub enrollment: &'a [u8],
}

/// The admission a lane is claimed under: the set bound to the execution in the role host
/// store, and the catalog it was admitted against.
#[derive(Clone, Copy, Debug)]
pub struct Admission<'a> {
    /// The admitted set, byte for byte the bound one.
    pub admitted: &'a AdmittedAssignments,
    /// The catalog that set names.
    pub catalog: &'a ResolvedCatalog,
}

/// Retained observations for a claimed lane. A missing entry or result leaves that phase unresolved.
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
    lane: Lane<'_>,
) -> Result<Option<Evidence>> {
    let mut stmt = db.prepare(
        "SELECT execution,enrollment,producer,invocation,attempt,packet,observation,result
         FROM claims LEFT JOIN entries USING(execution,role) LEFT JOIN results USING(execution,role)
         WHERE role=? AND (execution=? OR (producer=? AND (invocation=? OR attempt=?)))",
    )?;
    let mut rows = stmt.query(params![
        lane.role,
        execution,
        association.producer,
        association.invocation,
        association.attempt
    ])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    if row.get_ref(0)?.as_str().ok() != Some(execution)
        || row.get_ref(1)?.as_blob().ok() != Some(lane.enrollment)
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

/// Reads the exact lane evidence without creating a store or authorizing a launch.
pub fn lookup(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    lane: Lane<'_>,
) -> Result<Option<Evidence>> {
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(None);
    };
    find(&db, execution, association, lane)
}

/// The one committed opportunity to start a worker. Losing it leaves the claim indeterminate.
#[derive(Debug)]
pub struct Claim {
    db: Connection,
    execution: String,
    role: String,
}

/// What one claim commits: the binding's pins, the catalog's rules and the lane's worker.
struct Plan<'a> {
    catalog: &'a str,
    admitted: String,
    worker: &'a str,
    /// The single role whose retained result this lane consumes, if any.
    needs: Option<&'a str>,
    separations: BTreeSet<(&'a str, &'a str)>,
    dependencies: BTreeSet<(&'a str, &'a str)>,
}

/// Checks the lane against the original binding and the catalog, before any write.
fn plan<'a>(dir: &Path, execution: &str, role: &str, admission: Admission<'a>) -> Result<Plan<'a>> {
    let Admission { admitted, catalog } = admission;
    // Recovery rebinds the original: only the bound set, byte for byte, may claim a lane.
    let binding = role::lookup(dir, execution)?.ok_or(Error::Conflict)?;
    let bytes = admitted.canonical_bytes().map_err(|_| Error::Conflict)?;
    if &binding.catalog != catalog.catalog_digest()
        || &admitted.catalog_digest != catalog.catalog_digest()
        || binding.admitted != bytes
    {
        return Err(Error::Conflict);
    }
    let mut workers = admitted.assignments.iter().filter(|row| row.role == role);
    let (Some(assignment), None) = (workers.next(), workers.next()) else {
        return Err(Error::Conflict);
    };
    let definition = catalog.get(role).ok_or(Error::Conflict)?;
    let needs = match definition.depends_on.as_slice() {
        [] => None,
        [one] => Some(one.as_str()),
        // A lane consumes at most one predecessor result. More is outside this ledger.
        _ => return Err(Error::Conflict),
    };
    let mut separations = BTreeSet::new();
    let mut dependencies = BTreeSet::new();
    for row in &admitted.assignments {
        let role = catalog.get(&row.role).ok_or(Error::Conflict)?;
        for other in &role.separated_from {
            separations.insert(if role.key < *other {
                (role.key.as_str(), other.as_str())
            } else {
                (other.as_str(), role.key.as_str())
            });
        }
        for needed in &role.depends_on {
            dependencies.insert((role.key.as_str(), needed.as_str()));
        }
    }
    Ok(Plan {
        catalog: catalog.catalog_digest().as_str(),
        admitted: binding.digest.as_str().to_owned(),
        worker: assignment.enrollment.as_str(),
        needs,
        separations,
        dependencies,
    })
}

/// Cross-check the durable workers and their dependency and separation rules
/// against the original admission. A missing claim never proves non-entry.
/// Callers must also authenticate the packet and inspect each lane's frames.
pub fn verify_claims(dir: &Path, execution: &str, admission: Admission<'_>) -> Result<()> {
    role::verify_binding(dir, execution, admission.admitted, admission.catalog)?;
    let Some(mut db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(());
    };
    let tx = db.transaction()?;
    let mut claims = tx.prepare("SELECT role, worker FROM claims WHERE execution=?")?;
    let mut rows = claims.query([execution])?;
    let mut claimed = false;
    while let Some(row) = rows.next()? {
        let role = row.get_ref(0)?.as_str().map_err(|_| Error::Conflict)?;
        let worker = row.get_ref(1)?.as_str().map_err(|_| Error::Conflict)?;
        if !admission
            .admitted
            .assignments
            .iter()
            .any(|a| a.role == role && a.enrollment == worker)
        {
            return Err(Error::Conflict);
        }
        claimed = true;
    }
    // The plan and first claim commit together. No records can precede them.
    if !claimed {
        let orphan: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM plans WHERE execution=?1)
                 OR EXISTS(SELECT 1 FROM dependencies WHERE execution=?1)
                 OR EXISTS(SELECT 1 FROM separations WHERE execution=?1)
                 OR EXISTS(SELECT 1 FROM entries WHERE execution=?1)
                 OR EXISTS(SELECT 1 FROM results WHERE execution=?1)",
            [execution],
            |r| r.get(0),
        )?;
        return if orphan { Err(Error::Conflict) } else { Ok(()) };
    }
    let first = admission
        .admitted
        .assignments
        .first()
        .ok_or(Error::Conflict)?;
    let expected = plan(dir, execution, &first.role, admission)?;
    let valid: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM plans WHERE execution=?1 AND catalog=?2 AND admitted=?3)
          AND NOT EXISTS(SELECT 1 FROM entries LEFT JOIN claims USING(execution,role)
                         WHERE entries.execution=?1 AND claims.worker IS NULL)
          AND NOT EXISTS(SELECT 1 FROM results LEFT JOIN entries USING(execution,role)
                         WHERE results.execution=?1 AND entries.observation IS NULL)",
        params![execution, expected.catalog, expected.admitted],
        |r| r.get(0),
    )?;
    if !valid {
        return Err(Error::Conflict);
    }
    for (sql, rules) in [
        (
            "SELECT role,needs FROM dependencies WHERE execution=? ORDER BY role,needs",
            expected.dependencies,
        ),
        (
            "SELECT role,other FROM separations WHERE execution=? ORDER BY role,other",
            expected.separations,
        ),
    ] {
        super::verify_pairs(&tx, execution, sql, rules)?;
    }
    Ok(())
}

/// Commits the execution's plan with its first claim, or holds a later claim to the original.
fn commit_plan(tx: &Transaction<'_>, execution: &str, plan: &Plan<'_>) -> Result<()> {
    let original = tx
        .query_row(
            "SELECT catalog,admitted FROM plans WHERE execution=?",
            params![execution],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((catalog, admitted)) = original {
        if catalog != plan.catalog || admitted != plan.admitted {
            return Err(Error::Conflict);
        }
        return Ok(());
    }
    tx.execute(
        "INSERT INTO plans (execution,catalog,admitted) VALUES (?,?,?)",
        params![execution, plan.catalog, plan.admitted],
    )?;
    for (role, other) in &plan.separations {
        tx.execute(
            "INSERT INTO separations (execution,role,other) VALUES (?,?,?)",
            params![execution, role, other],
        )?;
    }
    for (role, needs) in &plan.dependencies {
        tx.execute(
            "INSERT INTO dependencies (execution,role,needs) VALUES (?,?,?)",
            params![execution, role, needs],
        )?;
    }
    Ok(())
}

/// Checks and writes one claim inside the caller's immediate transaction.
fn insert(
    tx: &Transaction<'_>,
    execution: &str,
    association: &Association<'_>,
    lane: Lane<'_>,
    plan: &Plan<'_>,
    predecessor: Option<&[u8]>,
    fresh: impl FnOnce() -> bool,
) -> Result<()> {
    if find(tx, execution, association, lane)?.is_some() {
        return Err(Error::Conflict);
    }
    match (plan.needs, predecessor) {
        (None, None) => {}
        (Some(needed), Some(expected)) if bounded(expected) => {
            let original: Option<Vec<u8>> = tx
                .query_row(
                    "SELECT result FROM claims JOIN results USING(execution,role)
                     WHERE execution=? AND role=? AND producer=? AND invocation=? AND attempt=? AND packet=?",
                    params![
                        execution,
                        needed,
                        association.producer,
                        association.invocation,
                        association.attempt,
                        association.packet
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            if original.as_deref() != Some(expected) {
                return Err(Error::Conflict);
            }
        }
        _ => return Err(Error::Conflict),
    }
    if !fresh() {
        return Err(Error::Expired);
    }
    commit_plan(tx, execution, plan)?;
    tx.execute(
        "INSERT INTO claims (execution,role,worker,enrollment,producer,invocation,attempt,packet)
         VALUES (?,?,?,?,?,?,?,?)",
        params![
            execution,
            lane.role,
            plan.worker,
            lane.enrollment,
            association.producer,
            association.invocation,
            association.attempt,
            association.packet
        ],
    )
    .map_err(|error| match error {
        // The separation and dependency triggers, and every uniqueness key, refuse here.
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Error::Conflict
        }
        _ => Error::Storage,
    })?;
    Ok(())
}

/// Take the parent writer lock before the lane lock, as receipt retention and
/// protected continuation do. A WAL read snapshot alone cannot exclude closure.
fn with_open_parent<T>(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    claim: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let path = dir.join("automation.sqlite3");
    // Refusing a missing reservation must not initialize a parent database.
    if reader(&path, super::LEDGER)?.is_none() {
        return Err(Error::Conflict);
    }
    let mut db = writer(&path, super::LEDGER)?;
    let guard = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let parent = super::find(&guard, association)?.ok_or(Error::Conflict)?;
    if parent.execution != execution
        || parent.receipt.is_some()
        || parent.continuation.is_some()
        || parent.original_pin != association.pin
    {
        return Err(Error::Conflict);
    }
    // No parent changes. Drop the guard only after the lane commit or rollback.
    claim()
}

/// Reserves one lane under the original reservation, the original binding and a live grant.
///
/// `admission` must hold the set bound to `execution` in the role host store. A role that
/// depends on another also needs `predecessor`, the exact retained result of that role. The caller verifies enrollment and result
/// authenticity before using this interface. The freshness check runs under both
/// writer locks and must not reenter the store. Worker I/O runs after both unlock.
pub fn reserve(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    lane: Lane<'_>,
    admission: Admission<'_>,
    predecessor: Option<&[u8]>,
    fresh: impl FnOnce() -> bool,
) -> Result<Claim> {
    if !bounded(lane.enrollment) {
        return Err(Error::Conflict);
    }
    with_open_parent(dir, execution, association, || {
        let plan = plan(dir, execution, lane.role, admission)?;
        let mut db = writer(&dir.join(DB), SCHEMA)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        insert(&tx, execution, association, lane, &plan, predecessor, fresh)?;
        tx.commit()?;
        Ok(Claim {
            db,
            execution: execution.to_owned(),
            role: lane.role.to_owned(),
        })
    })
}

/// A lane whose entry was observed. The only caller allowed to retain its verified response.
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
            params![self.execution, self.role, observation],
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
            params![claim.execution, claim.role, result],
        )?;
        Ok(())
    }
}

fn bounded(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_EVIDENCE
}

/// Physical entries the host independently observed for `role`, across executions.
pub fn entries(dir: &Path, role: &str) -> Result<u64> {
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(0);
    };
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM entries WHERE role=?",
        params![role],
        |row| row.get(0),
    )?;
    u64::try_from(count).map_err(|_| Error::Storage)
}

/// Claims inside the production transaction shape, reports readiness, and
/// aborts the process before or after commit. Used by the crash tests.
#[cfg(feature = "test-fault-injection")]
pub(crate) fn reserve_with_fault(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    lane: Lane<'_>,
    admission: Admission<'_>,
    commit: bool,
) -> Result<()> {
    with_open_parent(dir, execution, association, || {
        let plan = plan(dir, execution, lane.role, admission)?;
        let mut db = writer(&dir.join(DB), SCHEMA)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        insert(&tx, execution, association, lane, &plan, None, || true)?;
        if commit {
            tx.commit()?;
            eprintln!("fault-ready:exit-after-lane-claim-commit");
        } else {
            eprintln!("fault-ready:exit-after-lane-claim-before-commit");
        }
        std::process::abort()
    })
}
