//! Compare two disposable executions using the owner's retained observations.
//!
//! The trusted supervisor supplies measurements and conditions from the same
//! reservation as each checker registration. Never construct those inputs from
//! a guest response. The signed checker verifies the retained bytes only.
//! This projection has no execution, enrollment, grant or application path.
pub mod worker;

use crate::{
    automation::checker::{Historical, Registration, Scope},
    finite::{Agreement, EvidenceState, Response, Snapshot, Unavailable},
};
use psyche_core::digest::{Sha256Digest, digest};

/// Common immutable supervisor inputs. Identity, target revision, criteria,
/// worker enrollment and dependency vector come from the checker scopes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Conditions {
    /// Digest of the original disposable target at the registered revision.
    pub original: Sha256Digest,
    /// Immutable input snapshot including the project boundary.
    pub inputs: Sha256Digest,
    /// Exact runtime, executable environment and containment profile.
    pub runtime: Sha256Digest,
    /// Read-only effect policy and authorized staging boundary.
    pub policy: Sha256Digest,
    /// Wall time ceiling for one attempt.
    pub elapsed_limit_ms: u32,
    /// Memory ceiling for one attempt.
    pub memory_limit_bytes: u32,
}

/// Trusted supervisor observations, never guest assertions.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Measurements {
    /// Elapsed milliseconds rounded up.
    pub elapsed_ms: u32,
    /// Peak resident bytes.
    pub peak_bytes: u32,
    /// Visible target digest immediately after forced interruption.
    pub interrupted: Sha256Digest,
    /// Result digest after recovery of the interrupted trial.
    pub recovered: Sha256Digest,
    /// Retained independent interruption and recovery trace.
    pub recovery_receipt: Sha256Digest,
}

/// One complete owner read. Missing recovery or resource evidence cannot
/// populate this record. Unavailable current authority supplies no scope.
#[derive(Clone)]
pub struct Attempt<'a> {
    /// Conditions registered before entry.
    pub conditions: &'a Conditions,
    /// Immutable strategy and implementation identity.
    pub implementation: Sha256Digest,
    /// Independent host observations for this execution.
    pub measurement: Measurements,
    /// Authenticated checker terminal reopened from retained evidence.
    pub history: &'a Historical,
    /// Owner registration and settlement for this attempt.
    pub registration: &'a Registration,
    /// Current owner scope for this specific attempt.
    pub current: Option<&'a Scope>,
    /// Independently retained output of the uninterrupted run.
    pub bytes: &'a [u8],
    /// Independent supervisor commitment read from retained state. Never
    /// regenerate this field from a submitted comparison request.
    pub retained: Option<Sha256Digest>,
}

impl Attempt<'_> {
    /// Commitment for the trusted supervisor to retain at settlement.
    /// Covers the entire registration, independently measured recovery and
    /// immutable environment. The checker binds the exact bytes at comparison.
    pub fn fingerprint(&self) -> Result<Sha256Digest, Unavailable> {
        let registration = self.registration;
        digest(&(
            "psyche.rehearsal.attempt.v1",
            &registration.scope,
            &registration.execution,
            &registration.receipt,
            &registration.terminal,
            self.history.evidence(),
            self.conditions,
            &self.implementation,
            &self.measurement,
        ))
        .map_err(|_| Unavailable)
    }
}

impl std::fmt::Debug for Attempt<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attempt").finish_non_exhaustive()
    }
}

/// First disqualifying observation, in evaluation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Verdict {
    /// An observed resource ceiling was exceeded.
    OverBudget,
    /// The signed checker found different bytes.
    Mismatch,
    /// Interruption exposed changes to the visible original.
    OriginalChanged,
    /// Recovery failed to reproduce the checked output.
    RecoveryMismatch,
    /// All observations passed.
    Passed,
}

/// A borrowed proposal bound to the complete comparison. Carries no authority.
pub struct Proposal<'a> {
    key: Sha256Digest,
    bytes: &'a [u8],
}

impl std::fmt::Debug for Proposal<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposal").finish_non_exhaustive()
    }
}

impl Proposal<'_> {
    /// Stable identity, independent of presentation order.
    pub fn key(&self) -> &Sha256Digest {
        &self.key
    }
    /// Exact retained bytes for independent inspection.
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
}

/// Report in caller order. A tie requires an explicit choice outside this profile.
#[derive(Debug)]
pub struct Comparison<'a> {
    verdicts: [Verdict; 2],
    proposal: Option<Proposal<'a>>,
}

impl Comparison<'_> {
    /// Explain each candidate's result without revealing content.
    pub fn verdicts(&self) -> [Verdict; 2] {
        self.verdicts
    }
    /// Only a unique passing candidate can be proposed automatically.
    pub fn proposal(&self) -> Option<&Proposal<'_>> {
        self.proposal.as_ref()
    }
}

fn evaluate(
    agreement: &Agreement,
    snapshot: &Snapshot<'_>,
    attempt: &Attempt<'_>,
) -> Result<(Verdict, Sha256Digest), Unavailable> {
    let scope = &attempt.registration.scope;
    let measured = &attempt.measurement;
    let limits = attempt.conditions;
    if attempt.bytes.len() > 4096
        || Sha256Digest::from_raw_bytes(attempt.bytes) != scope.artifact
        || measured.elapsed_ms == 0
        || measured.peak_bytes == 0
        || limits.elapsed_limit_ms == 0
        || limits.memory_limit_bytes == 0
    {
        return Err(Unavailable);
    }
    let assessment = attempt
        .history
        .assess_bound(attempt.registration, attempt.current, snapshot.now)
        .map_err(|_| Unavailable)?;
    let matched = match agreement.observe(&assessment, None)? {
        EvidenceState::Current { .. } => true,
        EvidenceState::RegressionObserved { .. } => false,
        _ => return Err(Unavailable),
    };
    let verdict = if measured.elapsed_ms > limits.elapsed_limit_ms
        || measured.peak_bytes > limits.memory_limit_bytes
    {
        Verdict::OverBudget
    } else if !matched {
        Verdict::Mismatch
    } else if measured.interrupted != limits.original {
        Verdict::OriginalChanged
    } else if measured.recovered != scope.artifact {
        Verdict::RecoveryMismatch
    } else {
        Verdict::Passed
    };
    let key = attempt.fingerprint()?;
    if attempt.retained.as_ref() != Some(&key) {
        return Err(Unavailable);
    }
    Ok((verdict, key))
}

/// Compare independent alternatives in one current owner snapshot. Never
/// select a surviving candidate by silently dropping missing or stale evidence.
pub fn compare<'a>(
    agreement: &Agreement,
    snapshot: &Snapshot<'_>,
    [a, b]: [&Attempt<'a>; 2],
) -> Result<Comparison<'a>, Unavailable> {
    let (_, repairs) = agreement
        .remaining(Some(snapshot))
        .map_err(|_| Unavailable)?;
    let (left, right) = (a.registration, b.registration);
    if a.conditions != b.conditions
        || a.implementation == b.implementation
        || a.measurement.recovery_receipt == b.measurement.recovery_receipt
        || left.execution == right.execution
        || left.receipt == right.receipt
        || left.terminal == right.terminal
        || left.scope.packet == right.scope.packet
        || left.scope.dependencies != right.scope.dependencies
        || left.scope.target != right.scope.target
        || left.scope.expected != right.scope.expected
    {
        return Err(Unavailable);
    }
    let (first, x) = evaluate(agreement, snapshot, a)?;
    let (second, y) = evaluate(agreement, snapshot, b)?;
    let proposal = match (first == Verdict::Passed, second == Verdict::Passed) {
        _ if repairs == 0 || agreement.terms().response == Response::Observe => None,
        (true, false) => Some((a, x, y)),
        (false, true) => Some((b, y, x)),
        _ => None,
    };
    let proposal = match proposal {
        Some((chosen, selected, other)) => Some(Proposal {
            key: digest(&("psyche.rehearsal.proposal.v1", selected, other))
                .map_err(|_| Unavailable)?,
            bytes: chosen.bytes,
        }),
        None => None,
    };
    Ok(Comparison {
        verdicts: [first, second],
        proposal,
    })
}
