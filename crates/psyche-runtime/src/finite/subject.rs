//! Owner-local correlation for an explicitly accepted repeated check.
use super::{Assessment, IdentitySnapshot, Intent, Sha256Digest, Unavailable, digest};
use crate::automation::checker::{Historical, Registration, Scope};
pub use psyche_coven::automation::DispatchIdentity;
use time::OffsetDateTime;

/// Additional immutable intent constraint. Absence retains exact embodiment semantics.
pub const SUBJECT: &str = "psyche.finite-subject.v1";

/// Read from the owner's active definition, grant and identity ledger before dispatch.
/// No field may be inferred from a checker response.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerSubject {
    /// Expected stable fields of the signed invocation.
    pub dispatch: DispatchIdentity,
    /// Active ledger generation.
    pub generation: std::num::NonZeroU64,
    /// Complete identity bundle.
    pub bundle: Sha256Digest,
    /// Complete applicable authority restrictions.
    pub restrictions: Sha256Digest,
}

impl OwnerSubject {
    /// Domain-separated familiar pin for the opt-in profile only.
    pub fn pin(&self) -> Result<Sha256Digest, Unavailable> {
        digest(&(SUBJECT, self)).map_err(|_| Unavailable)
    }
}

/// Compare an owner's independent mapping with the original intent and snapshot.
pub(super) fn validate(
    intent: &Intent,
    identity: &IdentitySnapshot,
    terms: &super::Terms,
) -> Result<(), Unavailable> {
    if intent
        .constraints
        .keys()
        .any(|k| k.starts_with("psyche.finite-subject.") && k != SUBJECT)
    {
        return Err(Unavailable);
    }
    let Some(value) = intent.constraints.get(SUBJECT) else {
        return Ok(());
    };
    let owner: OwnerSubject = serde_json::from_value(value.clone()).map_err(|_| Unavailable)?;
    let d = &owner.dispatch;
    let principal = serde_json::json!({
        "principalId": d.principal,
        "authorizationProofRef": d.proof,
        "authenticationState": "authenticated"
    });
    if serde_json::to_value(&owner).map_err(|_| Unavailable)? != *value
        || owner.pin()? != terms.familiar
        || d.audience != psyche_coven::automation::AUDIENCE
        || d.principal != intent.principal_id
        || d.declaration != identity.declaration_digest
        || d.root != identity.familiar_id
        || d.revision == 0
        || !(1..=300).contains(&d.ceiling)
        || [&d.proof, &d.automation, &d.identity, &d.policy]
            .iter()
            .any(|s| s.is_empty())
        || digest(&(&d.audience, principal)).map_err(|_| Unavailable)? != terms.principal
    {
        return Err(Unavailable);
    }
    Ok(())
}

/// Owner's correlation of the exact dispatch to its independently resolved identity.
/// Supply only after verifying the ledger's binding for this attempt and principal.
#[derive(Clone, PartialEq, Eq)]
pub struct Mapping {
    /// Canonical packet in the producer reservation.
    pub packet: Sha256Digest,
    /// Complete fresh familiar binding in that reservation.
    pub embodiment: Sha256Digest,
    /// Independently resolved grant, restrictions and identity.
    pub owner: OwnerSubject,
}

impl Historical {
    /// Verify the complete attempt first. A missing active mapping (including
    /// revocation) supplies no current scope. A changed mapping cannot carry
    /// an agreement forward. Never use this projection for admission.
    pub fn assess_subject(
        &self,
        registered: &Registration,
        mapping: &Mapping,
        current: Option<(&Scope, &Mapping)>,
        now: OffsetDateTime,
    ) -> Result<Assessment, Unavailable> {
        if mapping.packet != registered.scope.packet
            || mapping.embodiment != registered.scope.familiar
            || mapping.owner.dispatch != self.identity
        {
            return Err(Unavailable);
        }
        if current.is_some_and(|(_, active)| active != mapping) {
            return Err(Unavailable);
        }
        let mut checked = self
            .assess_bound(registered, current.map(|(scope, _)| scope), now)
            .map_err(|_| Unavailable)?;
        checked.subject = Some(mapping.owner.pin()?);
        Ok(checked)
    }
}

impl std::fmt::Debug for OwnerSubject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnerSubject").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Mapping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mapping").finish_non_exhaustive()
    }
}
