//! Closed, historical repair observations. No launch, grant or application operation.
mod oracle;
use crate::{
    contracts::{RecordKind, strict_json},
    digest::{Sha256Digest as Hash, canonical_bytes, digest},
    id::RecordId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Domain for signed observations and owner-selected subject pins.
pub const PROFILE: &str = "psyche.repair.v1";
/// Maximum retained observations for one subject.
pub const LIMIT: usize = 64;

/// Payload-free validation failures. A refusal never changes the retained prefix.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Invalid or ambiguous wire representation.
    Malformed,
    /// Unsupported version.
    Unsupported,
    /// The configured commitment or a signed reference differs.
    Correlation,
    /// A required independent signature is missing or invalid.
    Signature,
    /// The identities or positions overlap.
    Separation,
    /// Unknown project, target, verifier or limits.
    Scope,
    /// The replacement is outside the closed artifact set.
    Artifact,
    /// The observation is outside the signed historical assignment window.
    Expired,
    /// An earlier event is required.
    Order,
    /// No complete verification is available.
    MissingVerification,
    /// Measured results disagree with independent replay.
    VerificationMismatch,
    /// A required verification failed.
    VerificationFailed,
    /// No approval of this exact proposal.
    ReviewRequired,
    /// No owner acceptance of this exact verdict.
    OwnerRequired,
    /// Terminal or stopped history cannot be extended.
    Closed,
    /// Another writer committed a different observation.
    Conflict,
    /// Missing, incomplete or unreadable retained evidence.
    Unavailable,
    /// Recording or reading is disabled.
    ProfileDisabled,
}
type Result<T> = std::result::Result<T, Refusal>;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Objective {
    Interval,
    Lower,
    Floor,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Party {
    identity: Hash,
    enrollment: Hash,
    key: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Subject {
    mission: Hash,
    task: RecordId,
    graph: RecordId,
    delegation: RecordId,
    lanes: [RecordId; 2],
    attempt: RecordId,
    execution: Hash,
    placement: Hash,
    objective: Objective,
    base: Hash,
    verifier: Hash,
    environment: Hash,
    timeout_ms: u32,
    valid_from: u64,
    expires: u64,
    issuer: Party,
    implementer: Party,
    supervisor: Party,
    reviewer: Party,
    owner: Party,
}

impl Subject {
    fn validate(&self, pin: &Hash) -> Result<()> {
        if hash(&(PROFILE, self))? != *pin {
            return Err(Refusal::Correlation);
        }
        if self.task.kind() != RecordKind::Intent
            || self.graph.kind() != RecordKind::Graph
            || self.delegation.kind() != RecordKind::Delegation
            || self.attempt.kind() != RecordKind::Attempt
            || self.lanes.iter().any(|n| n.kind() != RecordKind::GraphNode)
            || self.lanes[0] == self.lanes[1]
        {
            return Err(Refusal::Correlation);
        }
        let parties = [
            &self.issuer,
            &self.implementer,
            &self.supervisor,
            &self.reviewer,
            &self.owner,
        ];
        for (i, p) in parties.iter().enumerate() {
            if p.key.len() != 64
                || !p
                    .key
                    .bytes()
                    .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
            {
                return Err(Refusal::Signature);
            }
            if parties[..i]
                .iter()
                .any(|q| p.key == q.key || p.identity == q.identity || p.enrollment == q.enrollment)
            {
                return Err(Refusal::Separation);
            }
        }
        if self.valid_from >= self.expires
            || self.expires > 9_007_199_254_740_991
            || !(1..=15000).contains(&self.timeout_ms)
        {
            return Err(Refusal::Scope);
        }
        self.objective.pins(&self.base, &self.verifier)
    }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Approve,
    Reject,
    Revise,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Succeeded,
    Failed,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Body {
    Open {
        terms: Box<Subject>,
    },
    Propose {
        artifact: Hash,
        assignment: Hash,
    },
    Reserve {
        proposal: Hash,
        assignment: Hash,
    },
    Measure {
        reservation: Hash,
        artifact: Hash,
        elapsed_ms: u32,
        report: oracle::Report,
    },
    AdmitReview {
        measurement: Hash,
        assignment: Hash,
    },
    Review {
        admission: Hash,
        artifact: Hash,
        decision: Decision,
        rationale: Hash,
    },
    Accept {
        verdict: Hash,
        approval: RecordId,
    },
    Receipt {
        verdict: Hash,
        receipt: Hash,
        outcome: Outcome,
    },
    Acknowledge {
        receipt: Hash,
    },
    Cancel,
    Revoke,
    Interrupted,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    profile: String,
    subject: Hash,
    previous: Hash,
    at: u64,
    body: Body,
    signature: String,
    endorsement: String,
}

fn hash(value: &impl Serialize) -> Result<Hash> {
    digest(value).map_err(|_| Refusal::Malformed)
}

fn parse(raw: &[u8]) -> Result<Envelope> {
    let value = strict_json(raw).map_err(|_| Refusal::Malformed)?;
    if value["profile"] != PROFILE {
        return Err(Refusal::Unsupported);
    }
    let entry: Envelope = serde_json::from_value(value.clone()).map_err(|_| Refusal::Malformed)?;
    if serde_json::to_value(&entry).map_err(|_| Refusal::Malformed)? != value {
        return Err(Refusal::Malformed);
    }
    Ok(entry)
}

#[derive(Serialize)]
struct Revision {
    artifact: Hash,
    assignment: Hash,
    proposal: Hash,
    verifier_assignment: Option<Hash>,
    reservation: Option<Hash>,
    measurement: Option<Hash>,
    elapsed_ms: Option<u32>,
    report: Option<oracle::Report>,
    review_assignment: Option<Hash>,
    admission: Option<Hash>,
    verdict: Option<Hash>,
    decision: Option<Decision>,
    rationale: Option<Hash>,
    approval: Option<RecordId>,
}

impl Revision {
    fn passed(&self) -> Result<bool> {
        Ok(self
            .report
            .as_ref()
            .ok_or(Refusal::MissingVerification)?
            .failures
            == 0)
    }
    fn eligible(&self) -> Result<()> {
        if !self.passed()? {
            return Err(Refusal::VerificationFailed);
        }
        if self.decision != Some(Decision::Approve) {
            return Err(Refusal::ReviewRequired);
        }
        Ok(())
    }
}

#[derive(Serialize, Default)]
struct History {
    revisions: Vec<Revision>,
    receipt: Option<Hash>,
    outcome: Option<Outcome>,
    acknowledged: bool,
    stopped: Option<&'static str>,
}

impl History {
    fn stage(&self) -> &'static str {
        if let Some(reason) = self.stopped {
            return reason;
        }
        if self.acknowledged {
            return "acknowledged";
        }
        if self.receipt.is_some() {
            return "receipt_observed";
        }
        let Some(r) = self.revisions.last() else {
            return "awaiting_proposal";
        };
        if r.approval.is_some() {
            return "owner_accepted";
        }
        match r.decision {
            Some(Decision::Revise) => "revision_requested",
            Some(Decision::Reject) => "review_rejected",
            Some(Decision::Approve)
                if r.report.as_ref().is_some_and(|report| report.failures > 0) =>
            {
                "verification_failed"
            }
            Some(Decision::Approve) => "review_approved",
            None if r.admission.is_some() => "awaiting_review",
            None if r.report.is_some() => "measured",
            None if r.reservation.is_some() => "verification_pending",
            None => "proposal_retained",
        }
    }

    fn advance(&mut self, terms: &Subject, body: Body, link: &Hash) -> Result<()> {
        if self.stopped.is_some() || self.acknowledged {
            return Err(Refusal::Closed);
        }
        if let Some(original) = &self.receipt {
            if matches!(body,Body::Acknowledge{receipt} if receipt==*original) {
                self.acknowledged = true;
                return Ok(());
            }
            return Err(Refusal::Closed);
        }
        if let Body::Reserve { assignment, .. }
        | Body::AdmitReview { assignment, .. }
        | Body::Propose { assignment, .. } = &body
            && self.revisions.iter().any(|r| {
                r.assignment == *assignment
                    || r.verifier_assignment.as_ref() == Some(assignment)
                    || r.review_assignment.as_ref() == Some(assignment)
            })
        {
            return Err(Refusal::Correlation);
        }
        if let Body::Propose {
            artifact,
            assignment,
        } = body
        {
            if self.revisions.len() >= 8
                || self
                    .revisions
                    .last()
                    .is_some_and(|r| r.decision != Some(Decision::Revise))
            {
                return Err(Refusal::Order);
            }
            terms.objective.candidate(&artifact)?;
            if self.revisions.iter().any(|r| r.artifact == artifact) {
                return Err(Refusal::Correlation);
            }
            self.revisions.push(Revision {
                artifact,
                assignment,
                proposal: link.clone(),
                verifier_assignment: None,
                reservation: None,
                measurement: None,
                elapsed_ms: None,
                report: None,
                review_assignment: None,
                admission: None,
                verdict: None,
                decision: None,
                rationale: None,
                approval: None,
            });
            return Ok(());
        }
        match body {
            Body::Cancel => self.stopped = Some("cancel_pending"),
            Body::Revoke => self.stopped = Some("revoked"),
            Body::Interrupted
                if self
                    .revisions
                    .last()
                    .is_some_and(|r| r.reservation.is_some() && r.measurement.is_none()) =>
            {
                self.stopped = Some("verification_incomplete")
            }
            _ => self.continue_revision(terms, body, link)?,
        }
        Ok(())
    }

    fn continue_revision(&mut self, terms: &Subject, body: Body, link: &Hash) -> Result<()> {
        let r = self.revisions.last_mut().ok_or(Refusal::Order)?;
        match body {
            Body::Reserve {
                proposal,
                assignment,
            } if r.reservation.is_none() => {
                if proposal != r.proposal {
                    return Err(Refusal::Correlation);
                }
                r.reservation = Some(link.clone());
                r.verifier_assignment = Some(assignment);
            }
            Body::Measure {
                reservation,
                artifact,
                elapsed_ms,
                report,
            } if r.measurement.is_none() => {
                if Some(&reservation) != r.reservation.as_ref() || artifact != r.artifact {
                    return Err(Refusal::Correlation);
                }
                if elapsed_ms == 0
                    || elapsed_ms > terms.timeout_ms
                    || report != terms.objective.reproduce(&artifact, &reservation)?
                {
                    return Err(Refusal::VerificationMismatch);
                }
                r.elapsed_ms = Some(elapsed_ms);
                r.report = Some(report);
                r.measurement = Some(link.clone());
            }
            Body::AdmitReview {
                measurement,
                assignment,
            } if r.admission.is_none() => {
                if r.measurement.as_ref().ok_or(Refusal::MissingVerification)? != &measurement {
                    return Err(Refusal::Correlation);
                }
                r.review_assignment = Some(assignment);
                r.admission = Some(link.clone());
            }
            Body::Review {
                admission,
                artifact,
                decision,
                rationale,
            } if r.verdict.is_none() => {
                r.passed()?;
                if r.admission.as_ref() != Some(&admission) || artifact != r.artifact {
                    return Err(Refusal::Correlation);
                }
                r.decision = Some(decision);
                r.verdict = Some(link.clone());
                r.rationale = Some(rationale);
            }
            Body::Accept { verdict, approval } if r.approval.is_none() => {
                r.eligible()?;
                if r.verdict.as_ref() != Some(&verdict) || approval.kind() != RecordKind::Approval {
                    return Err(Refusal::Correlation);
                }
                r.approval = Some(approval);
            }
            Body::Receipt {
                verdict,
                receipt,
                outcome,
            } => {
                if outcome == Outcome::Succeeded {
                    r.eligible()?;
                    if r.approval.is_none() {
                        return Err(Refusal::OwnerRequired);
                    }
                } else if r.passed()? && r.decision != Some(Decision::Reject) {
                    return Err(Refusal::Order);
                }
                if r.verdict.as_ref() != Some(&verdict) {
                    return Err(Refusal::Correlation);
                }
                self.receipt = Some(receipt);
                self.outcome = Some(outcome);
            }
            _ => return Err(Refusal::Order),
        }
        Ok(())
    }
}

/// Reconstructed evidence with no dispatch or application capability.
#[derive(Debug)]
pub struct Checked {
    /// Owner-selected execution commitment for storage uniqueness.
    pub execution: Hash,
    /// Canonical original attempt.
    pub attempt: RecordId,
    /// Exact signed tip.
    pub tip: Hash,
    /// Bounded payload-free historical projection.
    pub view: Value,
}

/// Decode once into a closed representation before committing or comparing bytes.
pub fn normalize(raw: &[u8]) -> Result<Vec<u8>> {
    canonical_bytes(&parse(raw)?).map_err(|_| Refusal::Malformed)
}

/// Validate the complete prefix. The adapter verifies both the actor's signature
/// and the issuer's endorsement. The pin comes from independent owner configuration.
pub fn evaluate(
    pin: &Hash,
    records: &[Vec<u8>],
    verify: fn(&str, &[u8], &str) -> bool,
) -> Result<Checked> {
    if records.len() > LIMIT {
        return Err(Refusal::Order);
    }
    let mut history = History::default();
    let mut tip = pin.clone();
    let first = parse(records.first().ok_or(Refusal::Unavailable)?)?;
    let Body::Open { terms } = &first.body else {
        return Err(Refusal::Order);
    };
    terms.validate(pin)?;
    let mut last = terms.valid_from;
    for (index, raw) in records.iter().enumerate() {
        let event = parse(raw)?;
        if canonical_bytes(&event).map_err(|_| Refusal::Malformed)? != *raw {
            return Err(Refusal::Malformed);
        }
        if event.subject != *pin || event.previous != tip {
            return Err(Refusal::Correlation);
        }
        let actor = match &event.body {
            Body::Propose { .. } => &terms.implementer,
            Body::Measure { .. } | Body::Interrupted => &terms.supervisor,
            Body::Review { .. } => &terms.reviewer,
            Body::Accept { .. } | Body::Acknowledge { .. } => &terms.owner,
            _ => &terms.issuer,
        };
        let message = (PROFILE, pin, &tip, event.at, &event.body);
        let signed = canonical_bytes(&message).map_err(|_| Refusal::Malformed)?;
        let endorsed = canonical_bytes(&(
            "psyche.repair.endorse.v1",
            hash(&message)?,
            &event.signature,
        ))
        .map_err(|_| Refusal::Malformed)?;
        if !verify(&actor.key, &signed, &event.signature)
            || !verify(&terms.issuer.key, &endorsed, &event.endorsement)
        {
            return Err(Refusal::Signature);
        }
        if event.at < last || event.at >= terms.expires {
            return Err(Refusal::Expired);
        }
        last = event.at;
        tip = hash(&event)?;
        if index > 0 {
            history.advance(terms, event.body, &tip)?;
        }
    }
    let status = if history.receipt.is_some() {
        "settled"
    } else {
        "indeterminate"
    };
    let view = json!({
        "profile": PROFILE, "subject":pin, "tip":tip, "status":status,"stage":history.stage(),
        "mission":terms.mission, "task":terms.task, "graph":terms.graph,"delegation":terms.delegation,
        "lanes":terms.lanes,"attempt":terms.attempt,"execution":terms.execution,
        "placement":terms.placement,"objective":terms.objective,"base":terms.base,
        "implementer":terms.implementer.identity,"reviewer":terms.reviewer.identity,
        "supervisor":terms.supervisor.identity,"verifier":terms.verifier,
        "environment":terms.environment,"timeout_ms":terms.timeout_ms,
        "issuer":terms.issuer.identity,"owner":terms.owner.identity,
        "valid_from":terms.valid_from,"expires":terms.expires,"observed_at":last,
        "history":history,"application_authorized":false, "historical":true
    });
    Ok(Checked {
        execution: terms.execution.clone(),
        attempt: terms.attempt.clone(),
        tip,
        view,
    })
}
