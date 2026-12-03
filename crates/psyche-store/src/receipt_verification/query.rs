//! Read-only projections of the existing receipt ledger.

use std::path::Path;

use psyche_core::digest::Sha256Digest;
use rusqlite::{Transaction, params};

use super::history::{read, replay};
use super::{
    VerificationDecision, VerificationInput, VerificationSummary, load_registration,
    schema_present, validate_id,
};
use crate::{CURRENT_DATABASE_VERSION, StoreError, connection, migrations};

/// Registrations in verification ID order, backed by validated snapshots.
#[derive(Debug, Default)]
pub struct VerificationPage {
    /// Original inputs for correlation and the current validated disposition of each registration.
    pub entries: Vec<(VerificationInput, VerificationSummary)>,
    /// Last returned ID if more registrations follow this page.
    pub next_after: Option<String>,
}

/// Evidence metadata derived while checking one sealed observation.
#[derive(Debug, PartialEq, Eq)]
pub struct VerificationObservation {
    /// One-based durable position in the observation chain.
    pub sequence: u64,
    /// Effective decision after comparison with the original authenticated receipt.
    pub decision: VerificationDecision,
    /// Decision supplied by the pinned verifier before original-receipt comparison.
    pub verifier_decision: VerificationDecision,
    /// Evidence missing when this observation was recorded.
    pub missing_evidence: Vec<&'static str>,
    /// Digest of this observation's exact receipt bytes, when present.
    pub receipt_digest: Option<Sha256Digest>,
}

/// Registration and complete observation chain from a single validated database snapshot.
#[derive(Debug)]
pub struct VerificationHistory {
    /// Immutable original request, context and signer policy for deriving correlation.
    pub input: VerificationInput,
    /// Current outcome after replay through the registration's stored head digest.
    pub summary: VerificationSummary,
    /// Validated durable observations in ascending sequence order.
    pub observations: Vec<VerificationObservation>,
}

/// Lists a bounded page of registrations, strictly after the supplied verification ID.
pub fn list(path: &Path, after: Option<&str>, limit: u16) -> Result<VerificationPage, StoreError> {
    if !(1..=100).contains(&limit) {
        return Err(StoreError::InvalidVerification);
    }
    if let Some(cursor) = after {
        validate_id(cursor)?;
    }
    let page = read_snapshot(path, |tx| {
        // Seek on the primary key. With no cursor, include even a corrupt empty ID for validation.
        let mut statement = tx.prepare(
            "SELECT verification_id FROM receipt_verification_registrations_v1
             WHERE verification_id >= ?1 AND verification_id IS NOT ?2
             ORDER BY verification_id LIMIT ?3",
        )?;
        let mut ids = statement.query(params![after.unwrap_or(""), after, u32::from(limit) + 1])?;
        let mut page = VerificationPage::default();
        while let Some(row) = ids.next()? {
            let id = row
                .get_ref(0)?
                .as_str()
                .map_err(|_| StoreError::DatabaseCorruption)?;
            validate_id(id).map_err(|_| StoreError::DatabaseCorruption)?;
            if page.entries.len() == usize::from(limit) {
                page.next_after = page.entries.last().map(|(_, s)| s.verification_id.clone());
                break;
            }
            page.entries.push(read_summary(tx, id)?);
        }
        if after.is_none() && page.entries.is_empty() {
            // A real empty ledger contains neither requests nor observations. A lost registration
            // must not turn retained evidence into an apparently empty handoff.
            let orphaned = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM receipt_verification_requests_v1)
                     OR EXISTS (SELECT 1 FROM receipt_verification_observations_v1)",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if orphaned {
                return Err(StoreError::DatabaseCorruption);
            }
        }
        Ok(page)
    })?;
    Ok(page.unwrap_or_default())
}

fn read_summary(
    tx: &Transaction<'_>,
    id: &str,
) -> Result<(VerificationInput, VerificationSummary), StoreError> {
    let (input, registration) = load_registration(tx, id)?;
    let summary = read(tx, id, registration.seal)?.summary;
    Ok((input, summary))
}

/// Reads the original inputs and validated summary in one existing, read-only snapshot.
pub fn inspect(
    path: &Path,
    id: &str,
) -> Result<(VerificationInput, VerificationSummary), StoreError> {
    validate_id(id)?;
    read_snapshot(path, |tx| read_summary(tx, id))?.ok_or(StoreError::VerificationNotFound)
}

/// Replays a registration and projects each observation only after validating its evidence link.
pub fn history(path: &Path, id: &str) -> Result<VerificationHistory, StoreError> {
    validate_id(id)?;
    read_snapshot(path, |tx| {
        let (input, reg) = load_registration(tx, id)?;
        let mut observations = Vec::new();
        let summary = replay(tx, id, reg.seal, Some(&mut observations))?.summary;
        Ok(VerificationHistory {
            input,
            summary,
            observations,
        })
    })?
    .ok_or(StoreError::VerificationNotFound)
}

fn read_snapshot<T>(
    path: &Path,
    read: impl FnOnce(&Transaction<'_>) -> Result<T, StoreError>,
) -> Result<Option<T>, StoreError> {
    let Some(mut db) = connection::open_existing_reader(path)? else {
        return Ok(None);
    };
    let tx = db.transaction()?;
    let found = tx.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
    if found > CURRENT_DATABASE_VERSION {
        return Err(StoreError::UnsupportedDatabaseVersion { found });
    }
    // A genuine older schema is read as it is; reading never upgrades.
    migrations::validate_schema_at(&tx, found)?;
    let result = if schema_present(&tx)? {
        Some(read(&tx)?)
    } else {
        None
    };
    tx.commit()?;
    Ok(result)
}
