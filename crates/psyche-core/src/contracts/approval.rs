//! Experimental row 7 approval response and consumption records (#11).
//!
//! `psyche.approval.v1` stays the request. A response and each consumption
//! are separate append-only records, so recording an answer or a use never
//! rewrites the request. A response correlates the owning authority's
//! decision by digest and never replaces it.
#![allow(missing_docs)]

use serde::{Deserialize, Serialize};

use crate::contracts::{
    Approval, ContractError, RecordKind, SchemaKind, SchemaVersion, VersionedRecord, bounded,
    require_id, require_schema,
};
use crate::digest::Sha256Digest;
use crate::id::RecordId;

/// The closed outcome vocabulary of an approval response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approved,
    Denied,
    Expired,
    Withdrawn,
}

impl ApprovalDecision {
    /// Every decision, in declaration order.
    pub const ALL: [ApprovalDecision; 4] = [
        ApprovalDecision::Approved,
        ApprovalDecision::Denied,
        ApprovalDecision::Expired,
        ApprovalDecision::Withdrawn,
    ];

    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            ApprovalDecision::Approved => "approved",
            ApprovalDecision::Denied => "denied",
            ApprovalDecision::Expired => "expired",
            ApprovalDecision::Withdrawn => "withdrawn",
        }
    }
}

validated_struct! {
    /// One authenticated answer to one approval request.
    pub struct ApprovalResponse, ApprovalResponseWire {
        pub schema_version: SchemaVersion,
        pub approval_response_id: RecordId,
        pub approval_id: RecordId,
        pub node_id: RecordId,
        pub responder_principal_id: String,
        pub decision: ApprovalDecision,
        pub approved_action_digest: Sha256Digest,
        pub scope_digest: Sha256Digest,
        pub authority_evidence_digest: Sha256Digest,
        #[serde(with = "time::serde::rfc3339")]
        pub responded_at: time::OffsetDateTime,
    }
}

impl ApprovalResponse {
    pub fn validate(&self) -> Result<(), ContractError> {
        let s = SchemaKind::ApprovalResponse;
        require_schema(self.schema_version, s)?;
        require_id(
            &self.approval_response_id,
            RecordKind::ApprovalResponse,
            s,
            "approval_response_id",
        )?;
        require_id(&self.approval_id, RecordKind::Approval, s, "approval_id")?;
        require_id(&self.node_id, RecordKind::GraphNode, s, "node_id")?;
        bounded(
            &self.responder_principal_id,
            255,
            s,
            "responder_principal_id",
        )?;
        Ok(())
    }
}

impl VersionedRecord for ApprovalResponse {
    fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }
    fn record_id(&self) -> &RecordId {
        &self.approval_response_id
    }
}

validated_struct! {
    /// One use of an approved response by one attempt.
    pub struct ApprovalConsumption, ApprovalConsumptionWire {
        pub schema_version: SchemaVersion,
        pub approval_consumption_id: RecordId,
        pub approval_response_id: RecordId,
        pub approval_id: RecordId,
        pub attempt_id: RecordId,
        pub consumed_action_digest: Sha256Digest,
        #[serde(with = "time::serde::rfc3339")]
        pub consumed_at: time::OffsetDateTime,
    }
}

impl ApprovalConsumption {
    pub fn validate(&self) -> Result<(), ContractError> {
        let s = SchemaKind::ApprovalConsumption;
        require_schema(self.schema_version, s)?;
        require_id(
            &self.approval_consumption_id,
            RecordKind::ApprovalConsumption,
            s,
            "approval_consumption_id",
        )?;
        require_id(
            &self.approval_response_id,
            RecordKind::ApprovalResponse,
            s,
            "approval_response_id",
        )?;
        require_id(&self.approval_id, RecordKind::Approval, s, "approval_id")?;
        require_id(&self.attempt_id, RecordKind::Attempt, s, "attempt_id")?;
        Ok(())
    }
}

impl VersionedRecord for ApprovalConsumption {
    fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }
    fn record_id(&self) -> &RecordId {
        &self.approval_consumption_id
    }
}

/// Why a consumption is not covered by its request and response.
///
/// Every variant is a refusal. None of them authorizes a retry, and the
/// caller must not dispatch on any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalConsumptionDenial {
    /// The response names a different request.
    ResponseRequestMismatch,
    /// The response names a different node than the request.
    NodeMismatch,
    /// The consumption names a different response or request.
    ConsumptionCorrelationMismatch,
    /// The response is not `approved`.
    NotApproved,
    /// The response was recorded after the request expired.
    RespondedAfterExpiry,
    /// The consumption predates the response.
    ConsumedBeforeResponse,
    /// The consumption happened after the request expired.
    ConsumedAfterExpiry,
    /// The consumed action is not the approved action.
    ActionDigestMismatch,
    /// The response or request was already consumed.
    AlreadyConsumed,
}

impl ApprovalConsumptionDenial {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ResponseRequestMismatch => "approval_response_request_mismatch",
            Self::NodeMismatch => "approval_node_mismatch",
            Self::ConsumptionCorrelationMismatch => "approval_consumption_correlation_mismatch",
            Self::NotApproved => "approval_not_approved",
            Self::RespondedAfterExpiry => "approval_responded_after_expiry",
            Self::ConsumedBeforeResponse => "approval_consumed_before_response",
            Self::ConsumedAfterExpiry => "approval_consumed_after_expiry",
            Self::ActionDigestMismatch => "approval_action_digest_mismatch",
            Self::AlreadyConsumed => "approval_already_consumed",
        }
    }
}

/// Checks that `consumption` is the first use of an approved, unexpired
/// response to `request` for exactly the approved action.
///
/// `prior` holds every consumption already durably recorded. Any prior
/// consumption of the same response or the same request refuses, so an
/// approval is consumed at most once. The check is pure: it reads no store
/// and grants nothing. Passing it means the three records agree, not that
/// the owning authority's evidence was verified.
pub fn verify_approval_consumption(
    request: &Approval,
    response: &ApprovalResponse,
    consumption: &ApprovalConsumption,
    prior: &[ApprovalConsumption],
) -> Result<(), ApprovalConsumptionDenial> {
    use ApprovalConsumptionDenial as D;
    if response.approval_id != request.approval_id {
        return Err(D::ResponseRequestMismatch);
    }
    if response.node_id != request.node_id {
        return Err(D::NodeMismatch);
    }
    if consumption.approval_response_id != response.approval_response_id
        || consumption.approval_id != request.approval_id
    {
        return Err(D::ConsumptionCorrelationMismatch);
    }
    if response.decision != ApprovalDecision::Approved {
        return Err(D::NotApproved);
    }
    if response.responded_at > request.expires_at {
        return Err(D::RespondedAfterExpiry);
    }
    if consumption.consumed_at < response.responded_at {
        return Err(D::ConsumedBeforeResponse);
    }
    if consumption.consumed_at > request.expires_at {
        return Err(D::ConsumedAfterExpiry);
    }
    if consumption.consumed_action_digest != response.approved_action_digest {
        return Err(D::ActionDigestMismatch);
    }
    if prior.iter().any(|p| {
        p.approval_response_id == consumption.approval_response_id
            || p.approval_id == consumption.approval_id
    }) {
        return Err(D::AlreadyConsumed);
    }
    Ok(())
}
