//! Experimental row 6 lease and lease revocation records (#11).
//!
//! A lease is an append-only grant of one exact capability, over one scope,
//! on one node, to one holder, for one epoch and window. Renewal issues a new
//! lease naming its predecessor at the next epoch; revocation is a separate
//! record. Nothing here rewrites an earlier lease. Build's product lease
//! generation stays product-local (row 16), and actual runtime access still
//! goes to the resource owner.
#![allow(missing_docs)]

use serde::{Deserialize, Serialize};

use crate::contracts::{
    ContractError, RecordKind, SchemaKind, SchemaVersion, VersionedRecord, bounded, invalid,
    reason_code, require_id, require_schema, safe_integer,
};
use crate::digest::Sha256Digest;
use crate::id::RecordId;

validated_struct! {
    /// One grant of one capability.
    pub struct Lease, LeaseWire {
        pub schema_version: SchemaVersion,
        pub lease_id: RecordId,
        pub predecessor_lease_id: Option<RecordId>,
        pub holder_principal_id: String,
        pub node_id: RecordId,
        pub policy_revision: String,
        pub epoch: u64,
        pub capability: String,
        pub scope_digest: Sha256Digest,
        #[serde(with = "time::serde::rfc3339")]
        pub issued_at: time::OffsetDateTime,
        #[serde(with = "time::serde::rfc3339")]
        pub expires_at: time::OffsetDateTime,
    }
}

impl Lease {
    pub fn validate(&self) -> Result<(), ContractError> {
        let s = SchemaKind::Lease;
        require_schema(self.schema_version, s)?;
        require_id(&self.lease_id, RecordKind::Lease, s, "lease_id")?;
        if let Some(predecessor) = &self.predecessor_lease_id {
            require_id(predecessor, RecordKind::Lease, s, "predecessor_lease_id")?;
            if predecessor == &self.lease_id {
                return Err(invalid(s, "predecessor_lease_id"));
            }
        }
        bounded(&self.holder_principal_id, 255, s, "holder_principal_id")?;
        require_id(&self.node_id, RecordKind::GraphNode, s, "node_id")?;
        bounded(&self.policy_revision, 255, s, "policy_revision")?;
        safe_integer(self.epoch, s, "epoch")?;
        if self.epoch == 0 {
            return Err(invalid(s, "epoch"));
        }
        reason_code(&self.capability, s, "capability")?;
        if self.expires_at <= self.issued_at {
            return Err(invalid(s, "expires_at"));
        }
        Ok(())
    }
}

impl VersionedRecord for Lease {
    fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }
    fn record_id(&self) -> &RecordId {
        &self.lease_id
    }
}

/// Why a lease was revoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseRevocationReason {
    Released,
    Superseded,
    AuthorityRevoked,
    PolicyChanged,
}

impl LeaseRevocationReason {
    /// Every reason, in declaration order.
    pub const ALL: [LeaseRevocationReason; 4] = [
        LeaseRevocationReason::Released,
        LeaseRevocationReason::Superseded,
        LeaseRevocationReason::AuthorityRevoked,
        LeaseRevocationReason::PolicyChanged,
    ];

    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            LeaseRevocationReason::Released => "released",
            LeaseRevocationReason::Superseded => "superseded",
            LeaseRevocationReason::AuthorityRevoked => "authority_revoked",
            LeaseRevocationReason::PolicyChanged => "policy_changed",
        }
    }
}

validated_struct! {
    /// The revocation of one lease at its epoch.
    pub struct LeaseRevocation, LeaseRevocationWire {
        pub schema_version: SchemaVersion,
        pub lease_revocation_id: RecordId,
        pub lease_id: RecordId,
        pub node_id: RecordId,
        pub epoch: u64,
        pub reason: LeaseRevocationReason,
        pub revoked_by_principal_id: String,
        #[serde(with = "time::serde::rfc3339")]
        pub revoked_at: time::OffsetDateTime,
    }
}

impl LeaseRevocation {
    pub fn validate(&self) -> Result<(), ContractError> {
        let s = SchemaKind::LeaseRevocation;
        require_schema(self.schema_version, s)?;
        require_id(
            &self.lease_revocation_id,
            RecordKind::LeaseRevocation,
            s,
            "lease_revocation_id",
        )?;
        require_id(&self.lease_id, RecordKind::Lease, s, "lease_id")?;
        require_id(&self.node_id, RecordKind::GraphNode, s, "node_id")?;
        safe_integer(self.epoch, s, "epoch")?;
        if self.epoch == 0 {
            return Err(invalid(s, "epoch"));
        }
        bounded(
            &self.revoked_by_principal_id,
            255,
            s,
            "revoked_by_principal_id",
        )?;
        Ok(())
    }
}

impl VersionedRecord for LeaseRevocation {
    fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }
    fn record_id(&self) -> &RecordId {
        &self.lease_revocation_id
    }
}

/// What a holder presents, for example after a reconnect. Not a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeasePresentation {
    pub lease_id: RecordId,
    pub holder_principal_id: String,
    pub node_id: RecordId,
    pub policy_revision: String,
    pub epoch: u64,
    pub capability: String,
    pub scope_digest: Sha256Digest,
    pub presented_at: time::OffsetDateTime,
}

/// Why a presentation or renewal is not covered by the recorded leases.
///
/// Every variant is a refusal. None authorizes a retry, and the caller must
/// not dispatch on any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseDenial {
    /// The presentation names another lease.
    LeaseMismatch,
    /// Another holder.
    HolderMismatch,
    /// Another node.
    NodeMismatch,
    /// A different policy revision than the lease was issued under.
    StaleRevision,
    /// Another epoch than the lease's own.
    StaleEpoch,
    /// A later lease for the same node exists.
    Superseded,
    /// A different capability, including a wider one.
    CapabilityMismatch,
    /// A different scope, including a wider one.
    ScopeMismatch,
    /// Presented before the lease was issued.
    NotYetValid,
    /// Presented at or after expiry.
    Expired,
    /// A revocation names the lease.
    Revoked,
    /// A renewal that does not name the previous lease as predecessor.
    RenewalPredecessorMismatch,
    /// A renewal whose epoch is not the previous epoch plus one.
    RenewalEpochNotNext,
    /// A renewal issued outside the previous lease's window.
    RenewalOutsideWindow,
}

impl LeaseDenial {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LeaseMismatch => "lease_mismatch",
            Self::HolderMismatch => "lease_holder_mismatch",
            Self::NodeMismatch => "lease_node_mismatch",
            Self::StaleRevision => "lease_stale_revision",
            Self::StaleEpoch => "lease_stale_epoch",
            Self::Superseded => "lease_superseded",
            Self::CapabilityMismatch => "lease_capability_mismatch",
            Self::ScopeMismatch => "lease_scope_mismatch",
            Self::NotYetValid => "lease_not_yet_valid",
            Self::Expired => "lease_expired",
            Self::Revoked => "lease_revoked",
            Self::RenewalPredecessorMismatch => "lease_renewal_predecessor_mismatch",
            Self::RenewalEpochNotNext => "lease_renewal_epoch_not_next",
            Self::RenewalOutsideWindow => "lease_renewal_outside_window",
        }
    }
}

fn revoked(lease: &Lease, revocations: &[LeaseRevocation]) -> bool {
    // A revocation naming the lease refuses it even if its node or epoch
    // disagrees: an inconsistent revocation fails closed.
    revocations.iter().any(|r| r.lease_id == lease.lease_id)
}

/// Checks a presentation against the lease it names, every recorded lease
/// for that node, and every recorded revocation.
///
/// The presentation must repeat the lease exactly: holder, node, revision,
/// epoch, capability and scope. A later lease for the node makes this one
/// stale. The window is `issued_at <= presented_at < expires_at`. The check
/// is pure and grants nothing.
pub fn verify_lease_presentation(
    lease: &Lease,
    presentation: &LeasePresentation,
    node_leases: &[Lease],
    revocations: &[LeaseRevocation],
) -> Result<(), LeaseDenial> {
    use LeaseDenial as D;
    if presentation.lease_id != lease.lease_id {
        return Err(D::LeaseMismatch);
    }
    if presentation.holder_principal_id != lease.holder_principal_id {
        return Err(D::HolderMismatch);
    }
    if presentation.node_id != lease.node_id {
        return Err(D::NodeMismatch);
    }
    if presentation.policy_revision != lease.policy_revision {
        return Err(D::StaleRevision);
    }
    if presentation.epoch != lease.epoch {
        return Err(D::StaleEpoch);
    }
    if presentation.capability != lease.capability {
        return Err(D::CapabilityMismatch);
    }
    if presentation.scope_digest != lease.scope_digest {
        return Err(D::ScopeMismatch);
    }
    if revoked(lease, revocations) {
        return Err(D::Revoked);
    }
    if node_leases
        .iter()
        .any(|other| other.node_id == lease.node_id && other.epoch > lease.epoch)
    {
        return Err(D::Superseded);
    }
    if presentation.presented_at < lease.issued_at {
        return Err(D::NotYetValid);
    }
    if presentation.presented_at >= lease.expires_at {
        return Err(D::Expired);
    }
    Ok(())
}

/// Checks that `next` renews `previous` without widening it.
///
/// The renewal names `previous` as its predecessor, keeps the holder, node,
/// capability and scope, takes the next epoch and is issued inside the
/// previous window. A revoked lease cannot be renewed. The policy revision
/// may change, so a renewal is how a holder moves to a new revision.
pub fn verify_lease_renewal(
    previous: &Lease,
    next: &Lease,
    revocations: &[LeaseRevocation],
) -> Result<(), LeaseDenial> {
    use LeaseDenial as D;
    if next.predecessor_lease_id.as_ref() != Some(&previous.lease_id) {
        return Err(D::RenewalPredecessorMismatch);
    }
    if next.holder_principal_id != previous.holder_principal_id {
        return Err(D::HolderMismatch);
    }
    if next.node_id != previous.node_id {
        return Err(D::NodeMismatch);
    }
    if next.capability != previous.capability {
        return Err(D::CapabilityMismatch);
    }
    if next.scope_digest != previous.scope_digest {
        return Err(D::ScopeMismatch);
    }
    if previous.epoch.checked_add(1) != Some(next.epoch) {
        return Err(D::RenewalEpochNotNext);
    }
    if revoked(previous, revocations) {
        return Err(D::Revoked);
    }
    if next.issued_at < previous.issued_at || next.issued_at >= previous.expires_at {
        return Err(D::RenewalOutsideWindow);
    }
    Ok(())
}
