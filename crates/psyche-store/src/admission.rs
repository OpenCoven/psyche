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
use psyche_core::contracts::{CanonicalDocument, SchemaKind};
use psyche_core::id::RecordId;
use rusqlite::{Transaction, TransactionBehavior};

use crate::records::{self, InsertStatus};
use crate::{Store, StoreError};

/// Kinds that the generic `ingest` and `insert` paths refuse.
pub(crate) const ADMITTED_KINDS: [SchemaKind; 1] = [SchemaKind::ApprovalConsumption];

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
}

impl AdmissionDenial {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KindRequiresAdmission => "admission_kind_requires_admission",
            Self::ReferenceMissing => "admission_reference_missing",
            Self::Approval(denial) => denial.as_str(),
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
        Ok(findings)
    }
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
