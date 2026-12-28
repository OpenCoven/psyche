//! Versioned local adjuncts for immutable automation reservations and independent host observations.
use crate::{StoreError, connection};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::Path;

const RESERVATIONS: &str = "CREATE TABLE reservations (producer TEXT NOT NULL, invocation TEXT NOT NULL, attempt TEXT NOT NULL, execution TEXT PRIMARY KEY NOT NULL, packet BLOB NOT NULL, pin BLOB NOT NULL, permit BLOB NOT NULL, admitted_ms INTEGER NOT NULL, UNIQUE(producer,invocation), UNIQUE(producer,attempt)) STRICT";
const TERMINALS: &str = "CREATE TABLE terminals (execution TEXT PRIMARY KEY NOT NULL REFERENCES reservations(execution), receipt BLOB NOT NULL) STRICT";
const ENTRIES: &str = "CREATE TABLE entries (entry INTEGER PRIMARY KEY, execution TEXT NOT NULL UNIQUE, packet BLOB NOT NULL, producer TEXT NOT NULL, invocation TEXT NOT NULL, attempt TEXT NOT NULL, UNIQUE(producer,invocation), UNIQUE(producer,attempt)) STRICT";
const RESULTS: &str = "CREATE TABLE results (entry INTEGER PRIMARY KEY REFERENCES entries(entry), result BLOB NOT NULL) STRICT";
const LEDGER_V3: &[&str] = &[
    commitments::TABLE,
    commitments::OUTCOMES,
    RESERVATIONS,
    TERMINALS,
];
const LEDGER_V2: &[&str] = &[commitments::TABLE, RESERVATIONS, TERMINALS];
const LEDGER: &[&str] = &[RESERVATIONS, TERMINALS];
const HOST: &[&str] = &[ENTRIES, RESULTS];

/// Durable adjunct outcomes, without user payloads or database diagnostics.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Store unavailable, incompatible or corrupt.
    #[error("storage_unavailable")]
    Storage,
    /// Attempt, key or retained result conflicts with the first commitment.
    #[error("correlation_conflict")]
    Conflict,
    /// This exact protected approval already committed its fixture operation.
    #[error("approval_already_consumed")]
    Consumed,
    /// No new work may be reserved under the supplied authority.
    #[error("grant_expired")]
    Expired,
}
type Result<T> = std::result::Result<T, Error>;
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}
impl From<StoreError> for Error {
    fn from(_: StoreError) -> Self {
        Self::Storage
    }
}

// Both host stores project a bounded set of pairs from the same admission.
// Compare the ordered rows without collecting untrusted history.
fn verify_pairs<'a>(
    db: &Connection,
    execution: &str,
    sql: &str,
    expected: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    let mut stmt = db.prepare(sql)?;
    let mut actual = stmt.query([execution])?;
    for (role, target) in expected {
        let row = actual.next()?.ok_or(Error::Conflict)?;
        if row.get_ref(0)?.as_str().ok() != Some(role)
            || row.get_ref(1)?.as_str().ok() != Some(target)
        {
            return Err(Error::Conflict);
        }
    }
    if actual.next()?.is_some() {
        return Err(Error::Conflict);
    }
    Ok(())
}

fn records(db: &Connection) -> Result<Vec<String>> {
    Ok(db
        .prepare("SELECT sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}
fn validate(db: &Connection, ddl: &[&str]) -> Result<()> {
    let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let expected = match version {
        1 => ddl,
        2 if ddl == LEDGER => LEDGER_V2,
        2 if ddl == pair::SCHEMA => pair::SCHEMA_V2,
        3 if ddl == LEDGER => LEDGER_V3,
        _ => return Err(Error::Storage),
    };
    if records(db)? != expected {
        return Err(Error::Storage);
    }
    Ok(())
}
fn reader(path: &Path, ddl: &[&str]) -> Result<Option<Connection>> {
    let maximum = if ddl == LEDGER {
        3
    } else if ddl == pair::SCHEMA {
        2
    } else {
        1
    };
    let Some(mut db) = connection::open_versioned_reader(path, maximum)? else {
        return Ok(None);
    };
    // A concurrent first writer creates its private file before its atomic schema commit.
    // Distinguish that empty snapshot from partial DDL without combining two schema generations.
    let check = db.transaction()?;
    let version: u32 = check.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == 0 && records(&check)?.is_empty() {
        return Ok(None);
    }
    validate(&check, ddl)?;
    check.commit()?;
    Ok(Some(db))
}
fn writer(path: &Path, ddl: &[&str]) -> Result<Connection> {
    let (path, _) = connection::prepare(path)?;
    connection::validate_sidecars(&path)?;
    // Inspect both metadata fields in the same snapshot before changing any database or journal settings.
    {
        let mut preflight = connection::open_read_only(&path)?;
        let check = preflight.transaction()?;
        let version: u32 = check.pragma_query_value(None, "user_version", |r| r.get(0))?;
        match version {
            0 if records(&check)?.is_empty() => {}
            1..=3 => validate(&check, ddl)?,
            _ => return Err(Error::Storage),
        }
    }
    let mut db = connection::open_read_write(&path)?;
    connection::enforce_database_permissions(&path)?;
    connection::configure(&db)?;
    connection::enforce_sidecar_permissions(&path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: u32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == 0 {
        if !records(&tx)?.is_empty() {
            return Err(Error::Storage);
        }
        for stmt in ddl {
            tx.execute(stmt, [])?;
        }
        tx.pragma_update(None, "user_version", 1)?;
    }
    validate(&tx, ddl)?;
    tx.commit()?;
    Ok(db)
}

/// Original packet, independent pin and two uniqueness keys, authenticated by the caller.
#[derive(Debug)]
pub struct Association<'a> {
    /// Pinned producer instance.
    pub producer: &'a str,
    /// Signed idempotency key.
    pub invocation: &'a str,
    /// Signed attempt identity.
    pub attempt: &'a str,
    /// Full canonical authenticated invocation packet.
    pub packet: &'a [u8],
    /// Full canonical producer verification pin.
    pub pin: &'a [u8],
}

/// A committed reservation. Only the successful first transaction receives permission to enter the host.
#[derive(Debug)]
pub struct Reservation {
    /// Durable local execution identity.
    pub execution: String,
    /// This caller won the initial insertion and committed it.
    pub first: bool,
    /// Original independent pin, including its then-current validity metadata.
    pub original_pin: Vec<u8>,
    /// The live challenge response used at reservation.
    pub permit: Vec<u8>,
    /// UTC Unix milliseconds at reservation under the SQLite lock.
    pub admitted_ms: i64,
    /// Positive continuation commitment for participated graphs.
    pub continuation: Option<commitments::Commitment>,
    /// Previously verified, immutable receipt to recheck with current trust.
    pub receipt: Option<Vec<u8>>,
}

fn find(db: &Connection, a: &Association<'_>) -> Result<Option<Reservation>> {
    let mut stmt=db.prepare("SELECT invocation,attempt,packet,pin,execution,receipt,permit,admitted_ms FROM reservations LEFT JOIN terminals USING(execution) WHERE producer=? AND (invocation=? OR attempt=?)")?;
    let mut rows = stmt.query(params![a.producer, a.invocation, a.attempt])?;
    let Some(r) = rows.next()? else {
        return Ok(None);
    };
    if r.get_ref(0)?.as_str().ok() != Some(a.invocation)
        || r.get_ref(1)?.as_str().ok() != Some(a.attempt)
        || r.get_ref(2)?.as_blob().ok() != Some(a.packet)
    {
        return Err(Error::Conflict);
    }
    let res = Reservation {
        first: false,
        continuation: commitments::load(db, r.get_ref(4)?.as_str().map_err(|_| Error::Storage)?)?,
        original_pin: r.get(3)?,
        permit: r.get(6)?,
        admitted_ms: r.get(7)?,
        execution: r.get(4)?,
        receipt: r.get(5)?,
    };
    if let Some(c) = &res.continuation {
        c.check_terminal(res.receipt.as_deref())?;
    }
    let suffix = res
        .execution
        .strip_prefix("psyche-execution:")
        .ok_or(Error::Storage)?;
    if ulid::Ulid::from_string(suffix)
        .map_err(|_| Error::Storage)?
        .to_string()
        != suffix
    {
        return Err(Error::Storage);
    }
    if rows.next()?.is_some() {
        return Err(Error::Conflict);
    }
    Ok(Some(res))
}

/// Inspects the existing mapping without creating storage.
pub fn lookup(dir: &Path, a: &Association<'_>) -> Result<Option<Reservation>> {
    let Some(db) = reader(&dir.join("automation.sqlite3"), LEDGER)? else {
        return Ok(None);
    };
    find(&db, a)
}

/// Locate an existing reservation after losing even the first dispatch reply.
/// The caller must authenticate the bytes and check the original permit, host
/// and terminal using the exact signed association before reporting any effect.
pub fn invocation_packet(dir: &Path, producer: &str, invocation: &str) -> Result<Option<Vec<u8>>> {
    let Some(db) = reader(&dir.join("automation.sqlite3"), LEDGER)? else {
        return Ok(None);
    };
    Ok(db.query_row(
        "SELECT CASE WHEN length(packet) <= 262144 THEN packet END FROM reservations WHERE producer=? AND invocation=?",
        params![producer, invocation], |row| row.get(0),
    ).optional()?)
}

/// Loads the original authenticated invocation bytes for an execution. Callers must reverify
/// the packet, independently retained pin, permit, terminal and host evidence before use.
pub fn original_packet(dir: &Path, execution: &str) -> Result<Option<Vec<u8>>> {
    let Some(db) = reader(&dir.join("automation.sqlite3"), LEDGER)? else {
        return Ok(None);
    };
    Ok(db
        .query_row(
            "SELECT packet FROM reservations WHERE execution=?",
            [execution],
            |row| row.get(0),
        )
        .optional()?)
}

/// Atomically maps the producer key and attempt, and burns the one fresh dispatch reservation.
pub fn reserve(
    dir: &Path,
    a: &Association<'_>,
    permit: &[u8],
    fresh: impl FnOnce(i64) -> bool,
) -> Result<Reservation> {
    let mut db = writer(&dir.join("automation.sqlite3"), LEDGER)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(res) = find(&tx, a)? {
        return Ok(res);
    }
    let admitted_ms =
        i64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
            .map_err(|_| Error::Storage)?;
    if !fresh(admitted_ms) {
        return Err(Error::Expired);
    }
    let execution = format!("psyche-execution:{}", ulid::Ulid::new());
    tx.execute("INSERT INTO reservations(producer,invocation,attempt,execution,packet,pin,permit,admitted_ms) VALUES (?,?,?,?,?,?,?,?)",params![a.producer,a.invocation,a.attempt,execution,a.packet,a.pin,permit,admitted_ms])?;
    tx.commit()?;
    Ok(Reservation {
        execution,
        first: true,
        continuation: None,
        original_pin: a.pin.to_vec(),
        permit: permit.to_vec(),
        admitted_ms,
        receipt: None,
    })
}

/// Commits one already verified receipt, after rechecking the immutable association in the same transaction.
pub fn retain(dir: &Path, a: &Association<'_>, id: &str, receipt: &[u8]) -> Result<()> {
    retain_checked(dir, a, id, receipt, None, false)
}

/// Rechecks the signed continuation snapshot under the same lock that opens a pending step.
pub fn retain_with_continuation(
    dir: &Path,
    a: &Association<'_>,
    id: &str,
    receipt: &[u8],
    checked: Option<&protected::Record>,
) -> Result<()> {
    retain_checked(dir, a, id, receipt, checked, true)
}

fn retain_checked(
    dir: &Path,
    a: &Association<'_>,
    id: &str,
    receipt: &[u8],
    checked: Option<&protected::Record>,
    pair: bool,
) -> Result<()> {
    let mut db = writer(&dir.join("automation.sqlite3"), LEDGER)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let res = find(&tx, a)?.ok_or(Error::Conflict)?;
    if res.execution != id || (!pair && res.continuation.is_some()) {
        return Err(Error::Conflict);
    }
    if pair {
        let latest = protected::bound_lookup(dir, id, res.continuation.as_ref())?;
        if latest.as_ref() != checked
            || latest.is_some_and(|r| r.applied.is_none() && r.closed.is_none())
        {
            return Err(Error::Conflict);
        }
    }
    if let Some(original) = res.receipt {
        if original != receipt {
            return Err(Error::Conflict);
        }
    } else {
        if res.continuation.is_some() {
            commitments::append(&tx, id, 3, receipt)?;
        }
        tx.execute("INSERT INTO terminals VALUES (?,?)", params![id, receipt])?;
    }
    tx.commit()?;
    Ok(())
}

/// Independent effect-host ledger. The host commits entry before performing the operation.
#[derive(Debug)]
pub struct HostEntry {
    db: Connection,
    entry: i64,
}
impl HostEntry {
    /// Enters the host and commits a countable observation even if the process dies before output.
    pub fn enter(
        dir: &Path,
        id: &str,
        assoc: &Association<'_>,
        fresh: impl FnOnce() -> bool,
    ) -> Result<Self> {
        let mut db = writer(&dir.join("automation-host.sqlite3"), HOST)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reservation = lookup(dir, assoc)?.ok_or(Error::Conflict)?;
        if reservation.execution != id
            || reservation.receipt.is_some()
            || reservation.continuation.is_some()
            || reservation.original_pin != assoc.pin
        {
            return Err(Error::Conflict);
        }
        if !fresh() {
            return Err(Error::Expired);
        }
        tx.execute(
            "INSERT INTO entries(execution,packet,producer,invocation,attempt) VALUES (?,?,?,?,?)",
            params![
                id,
                assoc.packet,
                assoc.producer,
                assoc.invocation,
                assoc.attempt
            ],
        )?;
        let entry = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Self { db, entry })
    }
    /// Commits the original correlated result. No recovery path constructs a replacement.
    pub fn finish(self, result: &[u8]) -> Result<()> {
        self.db.execute(
            "INSERT INTO results VALUES (?,?)",
            params![self.entry, result],
        )?;
        Ok(())
    }
}

/// Retrieves a result by full packet and local execution, with exactly one matching host entry.
pub fn host_result(dir: &Path, id: &str, association: &Association<'_>) -> Result<Option<Vec<u8>>> {
    let Some(db) = reader(&dir.join("automation-host.sqlite3"), HOST)? else {
        return Ok(None);
    };
    let mut stmt=db.prepare("SELECT execution,packet,result,producer,invocation,attempt FROM entries LEFT JOIN results USING(entry) WHERE execution=? OR (producer=? AND (invocation=? OR attempt=?))")?;
    let mut rows = stmt.query(params![
        id,
        association.producer,
        association.invocation,
        association.attempt
    ])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    if row.get_ref(0)?.as_str().ok() != Some(id)
        || row.get_ref(1)?.as_blob().ok() != Some(association.packet)
        || row.get_ref(3)?.as_str().ok() != Some(association.producer)
        || row.get_ref(4)?.as_str().ok() != Some(association.invocation)
        || row.get_ref(5)?.as_str().ok() != Some(association.attempt)
    {
        return Err(Error::Conflict);
    }
    let result = row.get(2)?;
    if rows.next()?.is_some() {
        return Err(Error::Conflict);
    }
    Ok(result)
}

/// Number of actual entries observed by the execution host, independently of results and reservations.
pub fn host_count(dir: &Path) -> Result<u64> {
    let Some(db) = reader(&dir.join("automation-host.sqlite3"), HOST)? else {
        return Ok(0);
    };
    let count: i64 = db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))?;
    u64::try_from(count).map_err(|_| Error::Storage)
}

pub mod commitments;
pub mod lane;
pub mod pair;
pub mod protected;
pub mod rehearsal;
pub mod role;
