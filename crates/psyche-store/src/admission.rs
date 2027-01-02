//! Experimental store admission for kinds whose writes carry authority (#87).
//!
//! A record of an admitted kind is written only through its admission call,
//! which loads the records it references, runs the pure cross-record check
//! from `psyche-core` and inserts it, all inside one `IMMEDIATE` transaction.
//! The generic `Store::ingest` and `Store::insert` refuse these kinds. A
//! refusal writes nothing and permits no retry or redispatch by itself.
//! Admission applies to new writes only: stored rows are never rewritten,
//! and `Store::audit_admission` reports stored history it would now refuse.

use psyche_core::contracts::approval::{
    ApprovalConsumption, ApprovalConsumptionDenial, verify_approval_consumption,
};
use psyche_core::contracts::lease::{
    Lease, LeaseDenial, LeasePresentation, LeaseRevocation, verify_lease_presentation,
    verify_lease_renewal,
};
use psyche_core::contracts::{CanonicalDocument, SchemaKind};
use psyche_core::id::RecordId;
use rusqlite::{Transaction, TransactionBehavior};

use crate::records::{self, InsertStatus};
use crate::transition_rules::TransitionDenial;
use crate::{Store, StoreError};

/// Kinds that the generic `ingest` and `insert` paths refuse.
pub(crate) const ADMITTED_KINDS: [SchemaKind; 3] = [
    SchemaKind::ApprovalConsumption,
    SchemaKind::Lease,
    SchemaKind::LeaseRevocation,
];

/// Why admission refused a record. Every variant is a refusal: nothing was
/// written, and none of them authorizes a retry or redispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdmissionDenial {
    /// The kind is written only through its admission call.
    KindRequiresAdmission,
    /// A record the check needs is not stored yet.
    ReferenceMissing,
    /// `verify_approval_consumption` refused the consumption.
    Approval(ApprovalConsumptionDenial),
    /// `verify_lease_renewal` or `verify_lease_presentation` refused.
    Lease(LeaseDenial),
    /// Another stored lease already holds this node and epoch.
    LeaseEpochConflict,
    /// A fresh grant's epoch is not the node's highest stored epoch plus one.
    LeaseEpochNotNext,
    /// A fresh grant was issued while an unrevoked lease on the node was live.
    LeaseLiveOnNode,
    /// A revocation's node or epoch differs from the lease it names.
    LeaseRevocationMismatch,
    /// The lease already has a stored revocation.
    LeaseAlreadyRevoked,
    /// The experimental graph and node transition rules refused (#87 item C).
    Transition(TransitionDenial),
}

impl AdmissionDenial {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KindRequiresAdmission => "admission_kind_requires_admission",
            Self::ReferenceMissing => "admission_reference_missing",
            Self::Approval(denial) => denial.as_str(),
            Self::Lease(denial) => denial.as_str(),
            Self::LeaseEpochConflict => "lease_epoch_conflict",
            Self::LeaseEpochNotNext => "lease_epoch_not_next",
            Self::LeaseLiveOnNode => "lease_live_on_node",
            Self::LeaseRevocationMismatch => "lease_revocation_mismatch",
            Self::LeaseAlreadyRevoked => "lease_already_revoked",
            Self::Transition(denial) => denial.as_str(),
        }
    }
}

/// Result of one admission call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionOutcome {
    /// The record was checked and persisted.
    Admitted,
    /// The exact canonical record was already stored; nothing was written.
    AlreadyPresent,
}

/// One stored record that admission would refuse today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionFinding {
    /// Kind of the stored record.
    pub kind: SchemaKind,
    /// Identity of the stored record.
    pub record_id: RecordId,
    /// The refusal admission would return.
    pub reason: AdmissionDenial,
}

/// Refuses an admitted kind on the generic `ingest`/`insert` path.
pub(crate) fn refuse_generic_write(document: &CanonicalDocument) -> Result<(), StoreError> {
    let kind = document.schema_version().kind;
    match document.persistable_record_id() {
        Some(record_id) if ADMITTED_KINDS.contains(&kind) => Err(StoreError::AdmissionDenied {
            kind,
            record_id: record_id.clone(),
            reason: AdmissionDenial::KindRequiresAdmission,
        }),
        _ => Ok(()),
    }
}

impl Store {
    /// Admits one approval consumption if it is the first use of an
    /// approved, unexpired response for the approved action.
    ///
    /// The request (`apr_`) and response (`aps_`) must already be stored.
    /// Re-admitting the identical record returns `AlreadyPresent`.
    pub fn admit_approval_consumption(
        &mut self,
        consumption: &ApprovalConsumption,
    ) -> Result<AdmissionOutcome, StoreError> {
        consumption.validate()?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        protect_owner_request(
            &transaction,
            &consumption.approval_id,
            SchemaKind::ApprovalConsumption,
            &consumption.approval_consumption_id,
        )?;
        let status = admit_approval_consumption_in_transaction(&transaction, consumption)?;
        transaction.commit()?;
        Ok(match status {
            InsertStatus::Inserted => AdmissionOutcome::Admitted,
            InsertStatus::AlreadyPresent => AdmissionOutcome::AlreadyPresent,
        })
    }

    /// Lists stored records that admission would refuse today, in the order
    /// they were stored. Read-only: it changes and repairs nothing.
    pub fn audit_admission(&self) -> Result<Vec<AdmissionFinding>, StoreError> {
        let mut findings = Vec::new();
        let mut earlier: Vec<ApprovalConsumption> = Vec::new();
        for document in
            records::documents_in_storage_order(&self.connection, SchemaKind::ApprovalConsumption)?
        {
            let CanonicalDocument::ApprovalConsumption(consumption) = document else {
                return Err(StoreError::DatabaseCorruption);
            };
            if let Err(reason) =
                check_approval_consumption(&self.connection, &consumption, &earlier)?
            {
                findings.push(AdmissionFinding {
                    kind: SchemaKind::ApprovalConsumption,
                    record_id: consumption.approval_consumption_id.clone(),
                    reason,
                });
            }
            earlier.push(consumption);
        }

        // Leases and revocations are replayed together in storage order, so
        // each record is judged against what was stored before it.
        let mut stored = records::documents_with_storage_key(&self.connection, SchemaKind::Lease)?;
        stored.extend(records::documents_with_storage_key(
            &self.connection,
            SchemaKind::LeaseRevocation,
        )?);
        stored.sort_by_key(|(rowid, _)| *rowid);
        let mut leases: Vec<Lease> = Vec::new();
        let mut revocations: Vec<LeaseRevocation> = Vec::new();
        for (_, document) in stored {
            match document {
                CanonicalDocument::Lease(lease) => {
                    if let Err(reason) = check_lease(&lease, &leases, &revocations) {
                        findings.push(AdmissionFinding {
                            kind: SchemaKind::Lease,
                            record_id: lease.lease_id.clone(),
                            reason,
                        });
                    }
                    leases.push(lease);
                }
                CanonicalDocument::LeaseRevocation(revocation) => {
                    if let Err(reason) = check_lease_revocation(&revocation, &leases, &revocations)
                    {
                        findings.push(AdmissionFinding {
                            kind: SchemaKind::LeaseRevocation,
                            record_id: revocation.lease_revocation_id.clone(),
                            reason,
                        });
                    }
                    revocations.push(revocation);
                }
                _ => return Err(StoreError::DatabaseCorruption),
            }
        }
        Ok(findings)
    }

    /// Admits one lease: a renewal of the node's latest lease, or a fresh
    /// grant at the next epoch while no unrevoked lease on the node is live.
    ///
    /// Epochs are strictly monotonic per node. Re-admitting the identical
    /// record returns `AlreadyPresent`.
    pub fn admit_lease(&mut self, lease: &Lease) -> Result<AdmissionOutcome, StoreError> {
        lease.validate()?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let status = admit_lease_in_transaction(&transaction, lease)?;
        transaction.commit()?;
        Ok(outcome(status))
    }

    /// Admits one revocation of a stored lease at that lease's node and
    /// epoch. A lease is revoked at most once.
    pub fn admit_lease_revocation(
        &mut self,
        revocation: &LeaseRevocation,
    ) -> Result<AdmissionOutcome, StoreError> {
        revocation.validate()?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let status = admit_lease_revocation_in_transaction(&transaction, revocation)?;
        transaction.commit()?;
        Ok(outcome(status))
    }

    /// Checks a presentation against the stored lease it names, every stored
    /// lease for its node and every stored revocation. Read-only; grants
    /// nothing. A refusal is `AdmissionDenied` with kind `Lease`.
    pub fn verify_lease_presentation(
        &mut self,
        presentation: &LeasePresentation,
    ) -> Result<(), StoreError> {
        let deny = |reason| StoreError::AdmissionDenied {
            kind: SchemaKind::Lease,
            record_id: presentation.lease_id.clone(),
            reason,
        };
        // One read transaction gives one consistent snapshot.
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Deferred)?;
        let (leases, revocations) = lease_history(&transaction)?;
        transaction.commit()?;
        let Some(lease) = leases
            .iter()
            .find(|stored| stored.lease_id == presentation.lease_id)
        else {
            return Err(deny(AdmissionDenial::ReferenceMissing));
        };
        let node_leases: Vec<Lease> = leases
            .iter()
            .filter(|stored| stored.node_id == lease.node_id)
            .cloned()
            .collect();
        verify_lease_presentation(lease, presentation, &node_leases, &revocations)
            .map_err(|denial| deny(AdmissionDenial::Lease(denial)))
    }
}

/// Lease admission inside a caller-owned `IMMEDIATE` transaction.
pub(crate) fn admit_lease_in_transaction(
    transaction: &Transaction<'_>,
    lease: &Lease,
) -> Result<InsertStatus, StoreError> {
    lease.validate()?;
    let document = CanonicalDocument::Lease(lease.clone());
    admit_checked(transaction, &document, &lease.lease_id, |transaction| {
        let (leases, revocations) = lease_history(transaction)?;
        Ok(check_lease(lease, &leases, &revocations))
    })
}

/// Revocation admission inside a caller-owned `IMMEDIATE` transaction.
pub(crate) fn admit_lease_revocation_in_transaction(
    transaction: &Transaction<'_>,
    revocation: &LeaseRevocation,
) -> Result<InsertStatus, StoreError> {
    revocation.validate()?;
    let document = CanonicalDocument::LeaseRevocation(revocation.clone());
    admit_checked(
        transaction,
        &document,
        &revocation.lease_revocation_id,
        |transaction| {
            let (leases, revocations) = lease_history(transaction)?;
            Ok(check_lease_revocation(revocation, &leases, &revocations))
        },
    )
}

/// Admits any admitted kind inside a caller-owned transaction. Other kinds
/// are not admitted kinds and are refused as such. Used by the crash tests.
#[cfg(feature = "test-fault-injection")]
pub(crate) fn admit_document_in_transaction(
    transaction: &Transaction<'_>,
    document: &CanonicalDocument,
) -> Result<InsertStatus, StoreError> {
    match document {
        CanonicalDocument::ApprovalConsumption(consumption) => {
            admit_approval_consumption_in_transaction(transaction, consumption)
        }
        CanonicalDocument::Lease(lease) => admit_lease_in_transaction(transaction, lease),
        CanonicalDocument::LeaseRevocation(revocation) => {
            admit_lease_revocation_in_transaction(transaction, revocation)
        }
        other => Err(StoreError::NonPersistableKind {
            kind: other.schema_version().kind,
        }),
    }
}

fn outcome(status: InsertStatus) -> AdmissionOutcome {
    match status {
        InsertStatus::Inserted => AdmissionOutcome::Admitted,
        InsertStatus::AlreadyPresent => AdmissionOutcome::AlreadyPresent,
    }
}

/// Shared admission shape: an exact replay or an identity conflict is
/// settled by the canonical insert; otherwise `check` must pass first.
fn admit_checked(
    transaction: &Transaction<'_>,
    document: &CanonicalDocument,
    id: &RecordId,
    check: impl FnOnce(&Transaction<'_>) -> Result<Result<(), AdmissionDenial>, StoreError>,
) -> Result<InsertStatus, StoreError> {
    let kind = document.schema_version().kind;
    if records::load_document(transaction, kind, id)?.is_some() {
        return records::insert_canonical_in_transaction(transaction, document);
    }
    check(transaction)?.map_err(|reason| StoreError::AdmissionDenied {
        kind,
        record_id: id.clone(),
        reason,
    })?;
    records::insert_canonical_in_transaction(transaction, document)
}

fn lease_history(
    connection: &rusqlite::Connection,
) -> Result<(Vec<Lease>, Vec<LeaseRevocation>), StoreError> {
    let leases = records::documents_in_storage_order(connection, SchemaKind::Lease)?
        .into_iter()
        .map(|stored| match stored {
            CanonicalDocument::Lease(lease) => Ok(lease),
            _ => Err(StoreError::DatabaseCorruption),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let revocations = records::documents_in_storage_order(connection, SchemaKind::LeaseRevocation)?
        .into_iter()
        .map(|stored| match stored {
            CanonicalDocument::LeaseRevocation(revocation) => Ok(revocation),
            _ => Err(StoreError::DatabaseCorruption),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((leases, revocations))
}

/// The lease rules of #87 E2, over the leases and revocations stored before.
fn check_lease(
    lease: &Lease,
    leases: &[Lease],
    revocations: &[LeaseRevocation],
) -> Result<(), AdmissionDenial> {
    let node: Vec<&Lease> = leases
        .iter()
        .filter(|l| l.node_id == lease.node_id)
        .collect();
    if node.iter().any(|l| l.epoch == lease.epoch) {
        return Err(AdmissionDenial::LeaseEpochConflict);
    }
    let highest = node.iter().map(|l| l.epoch).max().unwrap_or(0);
    let next = highest
        .checked_add(1)
        .ok_or(AdmissionDenial::LeaseEpochNotNext)?;
    match &lease.predecessor_lease_id {
        Some(predecessor) => {
            let Some(previous) = leases.iter().find(|l| &l.lease_id == predecessor) else {
                return Err(AdmissionDenial::ReferenceMissing);
            };
            verify_lease_renewal(previous, lease, revocations).map_err(AdmissionDenial::Lease)?;
            // A valid renewal of a lease that is no longer the node's latest.
            if lease.epoch != next {
                return Err(AdmissionDenial::Lease(LeaseDenial::Superseded));
            }
        }
        None => {
            if lease.epoch != next {
                return Err(AdmissionDenial::LeaseEpochNotNext);
            }
            let live = node.iter().any(|l| {
                lease.issued_at < l.expires_at
                    && !revocations.iter().any(|r| r.lease_id == l.lease_id)
            });
            if live {
                return Err(AdmissionDenial::LeaseLiveOnNode);
            }
        }
    }
    Ok(())
}

fn check_lease_revocation(
    revocation: &LeaseRevocation,
    leases: &[Lease],
    revocations: &[LeaseRevocation],
) -> Result<(), AdmissionDenial> {
    let Some(lease) = leases.iter().find(|l| l.lease_id == revocation.lease_id) else {
        return Err(AdmissionDenial::ReferenceMissing);
    };
    if lease.node_id != revocation.node_id || lease.epoch != revocation.epoch {
        return Err(AdmissionDenial::LeaseRevocationMismatch);
    }
    if revocations
        .iter()
        .any(|r| r.lease_id == revocation.lease_id)
    {
        return Err(AdmissionDenial::LeaseAlreadyRevoked);
    }
    Ok(())
}

/// Admission inside a caller-owned `IMMEDIATE` transaction.
pub(crate) fn admit_approval_consumption_in_transaction(
    transaction: &Transaction<'_>,
    consumption: &ApprovalConsumption,
) -> Result<InsertStatus, StoreError> {
    consumption.validate()?;
    let document = CanonicalDocument::ApprovalConsumption(consumption.clone());
    let id = &consumption.approval_consumption_id;
    if records::load_document(transaction, SchemaKind::ApprovalConsumption, id)?.is_some() {
        // The identical record is `AlreadyPresent`; different content under
        // the same identity is `RecordConflict`. Neither writes.
        return records::insert_canonical_in_transaction(transaction, &document);
    }
    let prior = records::documents_in_storage_order(transaction, SchemaKind::ApprovalConsumption)?
        .into_iter()
        .map(|stored| match stored {
            CanonicalDocument::ApprovalConsumption(stored) => Ok(stored),
            _ => Err(StoreError::DatabaseCorruption),
        })
        .collect::<Result<Vec<_>, _>>()?;
    check_approval_consumption(transaction, consumption, &prior)?.map_err(|reason| {
        StoreError::AdmissionDenied {
            kind: SchemaKind::ApprovalConsumption,
            record_id: id.clone(),
            reason,
        }
    })?;
    records::insert_canonical_in_transaction(transaction, &document)
}

/// The outer error is a storage failure; the inner one is a refusal. A
/// storage failure is never reported as a missing reference.
fn check_approval_consumption(
    connection: &rusqlite::Connection,
    consumption: &ApprovalConsumption,
    prior: &[ApprovalConsumption],
) -> Result<Result<(), AdmissionDenial>, StoreError> {
    let response = match records::load_document(
        connection,
        SchemaKind::ApprovalResponse,
        &consumption.approval_response_id,
    )? {
        Some(CanonicalDocument::ApprovalResponse(response)) => response,
        Some(_) => return Err(StoreError::DatabaseCorruption),
        None => return Ok(Err(AdmissionDenial::ReferenceMissing)),
    };
    let request =
        match records::load_document(connection, SchemaKind::Approval, &consumption.approval_id)? {
            Some(CanonicalDocument::Approval(request)) => request,
            Some(_) => return Err(StoreError::DatabaseCorruption),
            None => return Ok(Err(AdmissionDenial::ReferenceMissing)),
        };
    Ok(
        verify_approval_consumption(&request, &response, consumption, prior)
            .map_err(AdmissionDenial::Approval),
    )
}

pub(crate) const OWNER_PROFILE: &str = "psyche.experimental.owner-answer.v1";
pub(crate) const OWNER_STORE: &str = "psyche.experimental.owner-store.v1";

/// A generic writer has no authenticated owner or current producer proof.
/// Keep this guard active even in builds without the offline candidate.
pub(crate) fn protect_owner_request(
    db: &rusqlite::Connection,
    request: &RecordId,
    kind: SchemaKind,
    record_id: &RecordId,
) -> Result<(), StoreError> {
    let protected:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM audit_events WHERE event_code=? OR (event_code=? AND correlation_id=?))",[OWNER_STORE, OWNER_PROFILE, request.as_str()],|row|row.get(0))?;
    if protected {
        return Err(StoreError::AdmissionDenied {
            kind,
            record_id: record_id.clone(),
            reason: AdmissionDenial::KindRequiresAdmission,
        });
    }
    Ok(())
}

/// Check after taking the writer lock so request registration cannot race ingestion.
pub(crate) fn guard_generic_response(
    tx: &Transaction<'_>,
    document: &CanonicalDocument,
) -> Result<(), StoreError> {
    if let CanonicalDocument::Approval(request) = document {
        protect_owner_request(
            tx,
            &request.approval_id,
            SchemaKind::Approval,
            &request.approval_id,
        )?;
    }
    if let CanonicalDocument::ApprovalResponse(response) = document {
        protect_owner_request(
            tx,
            &response.approval_id,
            SchemaKind::ApprovalResponse,
            &response.approval_response_id,
        )?;
    }
    Ok(())
}
