//! Durable binding of admitted orchestration role assignments (#127, M3b).
//!
//! One execution binds exactly one admitted set, produced by
//! `psyche_core::contracts::role::assignment::admit`. The first bind commits
//! the set's canonical bytes, its pins, one claim per assignment and the
//! catalog's separations in a single immediate transaction. A later bind of
//! the identical set returns the original binding, which is how recovery
//! rebinds after a restart. A different set for the same execution is a
//! conflict: a mid-flight role change is a new attempt behind the canonical
//! reconciliation rule, never a rewrite.
//!
//! The store enforces separation of duty itself. A trigger refuses a claim
//! whose enrollment already holds a role separated from it in the same
//! execution, even when the caller skipped the resolver.
//!
//! This database is separate from the two-lane pair host database, which is
//! unchanged.

use std::collections::BTreeSet;
use std::path::Path;

use psyche_core::contracts::role::ResolvedCatalog;
use psyche_core::contracts::role::assignment::{ADMISSION_SCHEMA_VERSION, AdmittedAssignments};
use psyche_core::digest::Sha256Digest;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use super::{Error, Result, reader, writer};

const ASSIGNMENTS: &str = "CREATE TABLE assignments (execution TEXT PRIMARY KEY NOT NULL, catalog TEXT NOT NULL, digest TEXT NOT NULL, admitted BLOB NOT NULL) STRICT";
const CLAIMS: &str = "CREATE TABLE claims (execution TEXT NOT NULL REFERENCES assignments(execution), role TEXT NOT NULL CHECK(length(role) BETWEEN 1 AND 64 AND role GLOB '[a-z]*' AND role NOT GLOB '*[^a-z0-9_]*' AND role NOT GLOB '*__*' AND role NOT GLOB '*_'), enrollment TEXT NOT NULL CHECK(length(enrollment) BETWEEN 1 AND 128), PRIMARY KEY(execution,role,enrollment)) STRICT";
const SEPARATED: &str = "CREATE TRIGGER claims_separated BEFORE INSERT ON claims WHEN EXISTS (SELECT 1 FROM claims AS held JOIN separations AS s ON s.execution = NEW.execution AND ((s.role = NEW.role AND s.other = held.role) OR (s.other = NEW.role AND s.role = held.role)) WHERE held.execution = NEW.execution AND held.enrollment = NEW.enrollment) BEGIN SELECT RAISE(ABORT, 'separated roles share an enrollment'); END";
const SEPARATIONS: &str = "CREATE TABLE separations (execution TEXT NOT NULL REFERENCES assignments(execution), role TEXT NOT NULL, other TEXT NOT NULL, PRIMARY KEY(execution,role,other), CHECK(role < other)) STRICT";
/// In `sqlite_schema` name order, as the shared validator compares it.
const SCHEMA: &[&str] = &[ASSIGNMENTS, CLAIMS, SEPARATED, SEPARATIONS];
const DB: &str = "automation-role-host.sqlite3";
/// Largest admitted set, in canonical bytes.
pub const MAX_ADMITTED_BYTES: usize = 64 * 1024;
/// Longest execution identity, in bytes.
pub const MAX_EXECUTION_BYTES: usize = 128;

/// The committed admitted set of one execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Durable local execution identity.
    pub execution: String,
    /// Pin of the catalog the set was admitted against.
    pub catalog: Sha256Digest,
    /// Pin of the admitted set: SHA-256 over `admitted`.
    pub digest: Sha256Digest,
    /// The admitted set's canonical bytes, exactly as first committed.
    pub admitted: Vec<u8>,
}

/// The outcome of [`bind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// The committed binding. On a rebind, the original.
    pub binding: Binding,
    /// This call committed the binding. False on a rebind.
    pub first: bool,
}

/// Binds `admitted` to `execution`, or rebinds the identical original.
///
/// The admitted set must name `catalog`, list only catalog roles at their
/// pinned versions, and fit [`MAX_ADMITTED_BYTES`]. Anything else, or a
/// different set already bound to the execution, is [`Error::Conflict`].
pub fn bind(
    dir: &Path,
    execution: &str,
    admitted: &AdmittedAssignments,
    catalog: &ResolvedCatalog,
) -> Result<Bound> {
    let prepared = prepare(execution, admitted, catalog)?;
    let mut db = writer(&dir.join(DB), SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let bound = insert(&tx, &prepared)?;
    tx.commit()?;
    Ok(bound)
}

/// Reads the original binding without creating a store.
pub fn lookup(dir: &Path, execution: &str) -> Result<Option<Binding>> {
    if !is_execution(execution) {
        return Err(Error::Conflict);
    }
    let Some(db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(None);
    };
    find(&db, execution)
}

// Recovery checks the binding and its normalized projections in one snapshot.
// A reservation may predate this transaction. Orphaned rows may not.
pub(super) fn verify_binding(
    dir: &Path,
    execution: &str,
    admitted: &AdmittedAssignments,
    catalog: &ResolvedCatalog,
) -> Result<()> {
    let Some(mut db) = reader(&dir.join(DB), SCHEMA)? else {
        return Ok(());
    };
    let tx = db.transaction()?;
    let Some(binding) = find(&tx, execution)? else {
        let orphan: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM claims WHERE execution=?1)
                 OR EXISTS(SELECT 1 FROM separations WHERE execution=?1)",
            [execution],
            |row| row.get(0),
        )?;
        return if orphan { Err(Error::Conflict) } else { Ok(()) };
    };
    let mut expected = prepare(execution, admitted, catalog)?;
    if binding != expected.binding {
        return Err(Error::Conflict);
    }
    expected.claims.sort_unstable();
    super::verify_pairs(
        &tx,
        execution,
        "SELECT role,enrollment FROM claims WHERE execution=? ORDER BY role,enrollment",
        expected.claims,
    )?;
    super::verify_pairs(
        &tx,
        execution,
        "SELECT role,other FROM separations WHERE execution=? ORDER BY role,other",
        expected.separations,
    )
}

struct Prepared<'a> {
    execution: &'a str,
    binding: Binding,
    claims: Vec<(&'a str, &'a str)>,
    separations: BTreeSet<(&'a str, &'a str)>,
}

fn prepare<'a>(
    execution: &'a str,
    admitted: &'a AdmittedAssignments,
    catalog: &'a ResolvedCatalog,
) -> Result<Prepared<'a>> {
    if !is_execution(execution)
        || admitted.schema_version != ADMISSION_SCHEMA_VERSION
        || &admitted.catalog_digest != catalog.catalog_digest()
        || admitted.assignments.is_empty()
    {
        return Err(Error::Conflict);
    }
    let mut claims = Vec::new();
    let mut separations = BTreeSet::new();
    for row in &admitted.assignments {
        let (Some(definition), Some(pin)) = (catalog.get(&row.role), catalog.pin(&row.role)) else {
            return Err(Error::Conflict);
        };
        if row.role_version != definition.version || &row.role_digest != pin {
            return Err(Error::Conflict);
        }
        claims.push((row.role.as_str(), row.enrollment.as_str()));
        for other in &definition.separated_from {
            let pair = if row.role < *other {
                (row.role.as_str(), other.as_str())
            } else {
                (other.as_str(), row.role.as_str())
            };
            separations.insert(pair);
        }
    }
    let bytes = admitted.canonical_bytes().map_err(|_| Error::Conflict)?;
    if bytes.len() > MAX_ADMITTED_BYTES {
        return Err(Error::Conflict);
    }
    Ok(Prepared {
        execution,
        binding: Binding {
            execution: execution.to_owned(),
            catalog: catalog.catalog_digest().clone(),
            digest: Sha256Digest::from_raw_bytes(&bytes),
            admitted: bytes,
        },
        claims,
        separations,
    })
}

/// Inserts a prepared binding inside the caller's immediate transaction, or
/// returns the identical original.
fn insert(tx: &Transaction<'_>, prepared: &Prepared<'_>) -> Result<Bound> {
    if let Some(original) = find(tx, prepared.execution)? {
        if original != prepared.binding {
            return Err(Error::Conflict);
        }
        return Ok(Bound {
            binding: original,
            first: false,
        });
    }
    let binding = &prepared.binding;
    tx.execute(
        "INSERT INTO assignments (execution,catalog,digest,admitted) VALUES (?,?,?,?)",
        params![
            binding.execution,
            binding.catalog.as_str(),
            binding.digest.as_str(),
            binding.admitted
        ],
    )?;
    for (role, other) in &prepared.separations {
        tx.execute(
            "INSERT INTO separations (execution,role,other) VALUES (?,?,?)",
            params![prepared.execution, role, other],
        )?;
    }
    for (role, enrollment) in &prepared.claims {
        tx.execute(
            "INSERT INTO claims (execution,role,enrollment) VALUES (?,?,?)",
            params![prepared.execution, role, enrollment],
        )
        .map_err(|error| match error {
            rusqlite::Error::SqliteFailure(failure, _)
                if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Error::Conflict
            }
            _ => Error::Storage,
        })?;
    }
    Ok(Bound {
        binding: binding.clone(),
        first: true,
    })
}

fn find(db: &Connection, execution: &str) -> Result<Option<Binding>> {
    let row = db
        .query_row(
            "SELECT catalog,digest,admitted FROM assignments WHERE execution=?",
            params![execution],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((catalog, digest, admitted)) = row else {
        return Ok(None);
    };
    let catalog = Sha256Digest::parse(&catalog).map_err(|_| Error::Storage)?;
    let digest = Sha256Digest::parse(&digest).map_err(|_| Error::Storage)?;
    // A stored set that no longer hashes to its pin is corruption, never a binding.
    if admitted.len() > MAX_ADMITTED_BYTES || Sha256Digest::from_raw_bytes(&admitted) != digest {
        return Err(Error::Storage);
    }
    Ok(Some(Binding {
        execution: execution.to_owned(),
        catalog,
        digest,
        admitted,
    }))
}

/// 1 to [`MAX_EXECUTION_BYTES`] printable, non-space ASCII bytes.
fn is_execution(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_EXECUTION_BYTES
        && value.bytes().all(|b| b.is_ascii_graphic())
}

/// Binds inside the production transaction shape, reports readiness, and
/// aborts the process before or after commit. Used by the crash tests.
#[cfg(feature = "test-fault-injection")]
pub(crate) fn bind_with_fault(
    dir: &Path,
    execution: &str,
    admitted: &AdmittedAssignments,
    catalog: &ResolvedCatalog,
    commit: bool,
) -> Result<()> {
    let prepared = prepare(execution, admitted, catalog)?;
    let mut db = writer(&dir.join(DB), SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    insert(&tx, &prepared)?;
    if commit {
        tx.commit()?;
        eprintln!("fault-ready:exit-after-role-binding-commit");
    } else {
        eprintln!("fault-ready:exit-after-role-binding-before-commit");
    }
    std::process::abort()
}
