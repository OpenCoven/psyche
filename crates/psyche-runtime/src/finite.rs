//! Read-only projection of a finite, accepted outcome over immutable intent records.
//!
//! Only the trusted owner may supply the accepted content digest and the current
//! revision. Matching bytes prove correlation, never acceptance or dispatch authority.
//! The existing intent wire format is unchanged. This module has no scheduler.
pub mod readback;
mod subject;

use crate::automation::checker::{Assessment, Finding, Scope};
use psyche_core::{
    contracts::{CanonicalDocument, IdentitySnapshot, Intent, SchemaKind},
    digest::{Sha256Digest, digest},
    id::RecordId,
};
use psyche_store::Store;
use std::num::{NonZeroU32, NonZeroU64};
pub use subject::{DispatchIdentity, Mapping, OwnerSubject, SUBJECT};
use time::OffsetDateTime;

/// Maximum response ceiling. All effects still need separate, current authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Response {
    /// Record evidence only.
    Observe,
    /// A demonstrated regression can support a proposal.
    Propose,
    /// Allow a request for exact protected authorization.
    RequestAuthorization,
}

/// Immutable agreement details. All owner references name exact revisions.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    /// Stable original intent across the revision chain.
    pub root: RecordId,
    /// Consecutive revision starting at one.
    pub revision: NonZeroU64,
    /// Full digest of the previous agreement, absent for the first revision.
    pub previous: Option<Sha256Digest>,
    /// Accepted principal together with its authorization audience.
    pub principal: Sha256Digest,
    /// Exact familiar binding, or [OwnerSubject::pin] only with [SUBJECT].
    pub familiar: Sha256Digest,
    /// Accepted success criteria.
    pub criteria: Sha256Digest,
    /// Project-relative target identities, observation boundary and platform list.
    pub scope: Sha256Digest,
    /// Accepted dependency triggers, distinct from their moving current revisions.
    pub triggers: Sha256Digest,
    /// Exact eligible checker and evidence policy.
    pub checker: Sha256Digest,
    /// Hard age limit measured from observation.
    pub freshness_seconds: NonZeroU32,
    /// Independent ceiling on checks.
    pub checks: NonZeroU32,
    /// Independent ceiling on repairs. Zero disables repair.
    pub repairs: u32,
    /// Accepted response ceiling.
    pub response: Response,
    /// Inclusive start.
    #[serde(with = "time::serde::rfc3339")]
    pub start: OffsetDateTime,
    /// Exclusive expiry.
    #[serde(with = "time::serde::rfc3339")]
    pub expiry: OffsetDateTime,
}

/// Correlated agreement with no mutable policy fields.
pub struct Agreement {
    intent: Intent,
    identity: IdentitySnapshot,
    terms: Terms,
    key: Sha256Digest,
}

/// Missing or inconsistent owner evidence.
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// Independent stop conditions. These never settle an existing operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Not started yet.
    Pending,
    /// Newer accepted terms displaced this revision.
    Superseded,
    /// An explicit suspension.
    Paused,
    /// The accepted window ended.
    Expired,
    /// Authorization withdrawn.
    Revoked,
    /// Current accounting cannot prove a remaining allowance.
    BudgetExhausted,
    /// No applicable agreement or authority.
    Blocked,
}

/// The authoritative owner supplies one consistent read including outstanding reservations.
/// A missing snapshot cannot establish any eligibility.
#[derive(Debug)]
pub struct Snapshot<'a> {
    /// Current accepted agreement digest.
    pub revision: &'a Sha256Digest,
    /// Owner clock.
    pub now: OffsetDateTime,
    /// Current stop policy.
    pub control: Control,
    /// Checks spent or reserved.
    pub checks: u32,
    /// Repairs spent or reserved.
    pub repairs: u32,
}

/// Explicit lifecycle control in the owner read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// No pause or revocation recorded.
    Active,
    /// New work is paused.
    Paused,
    /// New work is permanently revoked for this revision.
    Revoked,
}

/// Maintained-outcome interpretation of authenticated checker evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceState {
    /// Fresh applicable evidence currently satisfies the accepted criterion.
    Current {
        /// Exact authenticated terminal evidence.
        evidence: Sha256Digest,
    },
    /// An applicable authenticated check demonstrated a regression.
    RegressionObserved {
        /// Exact authenticated terminal evidence.
        evidence: Sha256Digest,
        /// Stable remediation identity from the checker assessment.
        remediation: Sha256Digest,
    },
    /// Fresh evidence restored a previously demonstrated regression.
    Restored {
        /// Exact fresh authenticated terminal evidence.
        evidence: Sha256Digest,
        /// Remediation identity of the prior regression.
        remediation: Sha256Digest,
    },
    /// Historical evidence is authentic but no longer applicable or fresh.
    Stale,
    /// Current applicability or authority could not be established.
    Unknown,
}

/// Informational owner projection. It is never an admission or authorization token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eligibility {
    /// Remaining checks including current reservations.
    pub checks_remaining: u32,
    /// Remaining repairs including current reservations.
    pub repairs_remaining: u32,
    /// Whether another check can be requested from the authoritative owner.
    pub check: bool,
    /// Highest accepted response for a demonstrated regression, if budget permits.
    pub response: Option<Response>,
}

/// Opt-in constraint in an otherwise unchanged canonical Intent.
pub const CONSTRAINT: &str = "psyche.finite-outcome.v1";

fn retained_terms(intent: &Intent) -> Result<Terms, Unavailable> {
    let value = intent.constraints.get(CONSTRAINT).ok_or(Unavailable)?;
    if !value.is_object() {
        return Err(Unavailable);
    }
    let terms: Terms = serde_json::from_value(value.clone()).map_err(|_| Unavailable)?;
    // Serde can accept an omitted Option or an alternative enum encoding.
    // Require the exact named representation, including a null first predecessor.
    if &serde_json::to_value(&terms).map_err(|_| Unavailable)? != value {
        return Err(Unavailable);
    }
    Ok(terms)
}

/// Compute a content commitment for owner review. This is never an approval.
pub fn fingerprint(
    intent: &Intent,
    terms: &Terms,
    identity: &IdentitySnapshot,
) -> Result<Sha256Digest, Unavailable> {
    intent.validate().map_err(|_| Unavailable)?;
    identity.validate().map_err(|_| Unavailable)?;
    subject::validate(intent, identity, terms)?;
    if identity.snapshot_id != intent.familiar_snapshot_id
        || identity.principal_id != intent.principal_id
        || identity.resolved_at > intent.created_at
        || &retained_terms(intent)? != terms
        || terms.start >= terms.expiry
        || terms.start < intent.created_at
        || intent.required_evidence.is_empty()
        || terms.response == Response::Observe && terms.repairs != 0
    {
        return Err(Unavailable);
    }
    digest(&(CONSTRAINT, intent, identity)).map_err(|_| Unavailable)
}

impl Agreement {
    /// Reopen immutable canonical intent bytes. The owner supplies the accepted
    /// digest separately, never copied from a model or an untrusted observation.
    pub fn reopen(
        store: &Store,
        id: &RecordId,
        accepted: &Sha256Digest,
        previous: Option<&Agreement>,
    ) -> Result<Self, Unavailable> {
        let Some(CanonicalDocument::Intent(intent)) = store
            .load(SchemaKind::Intent, id)
            .map_err(|_| Unavailable)?
        else {
            return Err(Unavailable);
        };
        let terms = retained_terms(&intent)?;
        let Some(CanonicalDocument::IdentitySnapshot(identity)) = store
            .load(SchemaKind::IdentitySnapshot, &intent.familiar_snapshot_id)
            .map_err(|_| Unavailable)?
        else {
            return Err(Unavailable);
        };
        let key = fingerprint(&intent, &terms, &identity)?;
        if &key != accepted {
            return Err(Unavailable);
        }
        match previous {
            None if terms.revision.get() == 1 && terms.previous.is_none() && terms.root == *id => {}
            Some(old)
                if terms.previous.as_ref() == Some(&old.key)
                    && old.terms.revision.get().checked_add(1) == Some(terms.revision.get())
                    && old.terms.root == terms.root
                    && old.intent.intent_id != *id
                    && terms.root != *id
                    && old.intent.principal_id == intent.principal_id
                    && old.intent.project_id == intent.project_id
                    // A previously used immutable record can never return later in the chain.
                    && intent.created_at > old.intent.created_at => {}
            _ => return Err(Unavailable),
        }
        Ok(Self {
            intent,
            identity,
            terms,
            key,
        })
    }
    /// Exact terms and intent reference for subsequent observations.
    pub fn key(&self) -> &Sha256Digest {
        &self.key
    }
    /// Historical intent, also available when the agreement has stopped.
    pub fn intent(&self) -> &Intent {
        &self.intent
    }
    /// Exact historical snapshot. Current eligibility requires an independent owner read.
    pub fn identity(&self) -> &IdentitySnapshot {
        &self.identity
    }
    /// Immutable accepted terms.
    pub fn terms(&self) -> &Terms {
        &self.terms
    }

    fn accepts_scope(&self, scope: &Scope, subject: Option<&Sha256Digest>) -> bool {
        scope.principal == self.terms.principal
            && self.intent.constraints.contains_key(SUBJECT) == subject.is_some()
            && subject.unwrap_or(&scope.familiar) == &self.terms.familiar
            && scope.agreement == self.key
            && scope.boundaries == self.terms.scope
            && scope.criteria == self.terms.criteria
            && scope.workers == self.terms.checker
            && scope.max_age_seconds == self.terms.freshness_seconds
    }

    /// Interpret one authenticated checker assessment without admitting work.
    /// Missing current scope remains unknown. Changed or expired scope is stale,
    /// never a demonstrated regression. A summary cannot prove observation order.
    /// Use [Self::observe_after] with the retained assessment to establish restoration.
    pub fn observe(
        &self,
        assessment: &Assessment,
        previous: Option<&EvidenceState>,
    ) -> Result<EvidenceState, Unavailable> {
        if !self.accepts_scope(assessment.registered(), assessment.subject.as_ref()) {
            return Err(Unavailable);
        }
        let evidence = assessment.evidence().clone();
        match assessment.finding() {
            Finding::Match => match previous {
                Some(EvidenceState::RegressionObserved { .. }) => Ok(EvidenceState::Stale),
                _ => Ok(EvidenceState::Current { evidence }),
            },
            Finding::Mismatch(remediation) => Ok(EvidenceState::RegressionObserved {
                evidence,
                remediation: remediation.clone(),
            }),
            Finding::Inapplicable if assessment.current().is_none() => Ok(EvidenceState::Unknown),
            Finding::Inapplicable | Finding::OutsideWindow => Ok(EvidenceState::Stale),
        }
    }

    /// Compare a fresh owner assessment with a retained, previously applicable regression.
    /// The signed decision must follow settlement of the regression. The owner still
    /// supplies the current scope and enforces admission and any protected operation.
    pub fn observe_after(
        &self,
        assessment: &Assessment,
        regression: &Assessment,
    ) -> Result<EvidenceState, Unavailable> {
        let EvidenceState::RegressionObserved { remediation, .. } =
            self.observe(regression, None)?
        else {
            return Err(Unavailable);
        };
        let state = self.observe(assessment, None)?;
        if matches!(state, EvidenceState::Unknown | EvidenceState::Stale) {
            return Ok(state);
        }
        let prior = regression.registered();
        let current = assessment.registered();
        if current.target != prior.target || current.expected != prior.expected {
            return Err(Unavailable);
        }
        if current == prior && assessment.evidence() == regression.evidence() {
            return Ok(state);
        }
        if !assessment.follows(regression) {
            return Ok(EvidenceState::Stale);
        }
        match state {
            EvidenceState::Current { evidence } => Ok(EvidenceState::Restored {
                evidence,
                remediation,
            }),
            other => Ok(other),
        }
    }

    /// Project independent check and repair limits for an already classified state.
    /// The authoritative owner still performs atomic admission and accounting.
    pub fn eligibility(
        &self,
        state: &EvidenceState,
        snapshot: Option<&Snapshot<'_>>,
    ) -> Result<Eligibility, Stop> {
        let (checks, repairs) = self.remaining(snapshot)?;
        let response = match state {
            EvidenceState::RegressionObserved { .. }
                if self.terms.response == Response::Observe =>
            {
                Some(Response::Observe)
            }
            EvidenceState::RegressionObserved { .. } if repairs > 0 => Some(self.terms.response),
            _ => None,
        };
        Ok(Eligibility {
            checks_remaining: checks,
            repairs_remaining: repairs,
            check: checks > 0,
            response,
        })
    }

    /// Report remaining check and repair ceilings, never an admission token.
    /// A depleted dimension does not silently transfer or consume the other.
    pub fn remaining(&self, snapshot: Option<&Snapshot<'_>>) -> Result<(u32, u32), Stop> {
        let s = snapshot.ok_or(Stop::Blocked)?;
        if s.revision != &self.key {
            return Err(Stop::Superseded);
        }
        if s.control == Control::Revoked {
            return Err(Stop::Revoked);
        }
        if s.now >= self.terms.expiry {
            return Err(Stop::Expired);
        }
        if s.control == Control::Paused {
            return Err(Stop::Paused);
        }
        if s.now < self.terms.start {
            return Err(Stop::Pending);
        }
        let checks = self
            .terms
            .checks
            .get()
            .checked_sub(s.checks)
            .ok_or(Stop::Blocked)?;
        let repairs = self
            .terms
            .repairs
            .checked_sub(s.repairs)
            .ok_or(Stop::Blocked)?;
        if checks == 0 && repairs == 0 {
            return Err(Stop::BudgetExhausted);
        }
        Ok((checks, repairs))
    }
}

impl std::fmt::Debug for Agreement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agreement").finish_non_exhaustive()
    }
}
