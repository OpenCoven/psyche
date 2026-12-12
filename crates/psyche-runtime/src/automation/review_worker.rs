//! Closed stdio protocol for the two separately installed working-role workers (#157).
//!
//! The implementer proposes and the reviewer gates the proposal. The operation is
//! deterministic: the proposal is the signed text, verbatim, and the reviewer approves it
//! exactly when it is not empty. The runtime recomputes each frame from the signed input
//! and retains only a frame that matches.
use super::pair_worker::{Disposition, read_frame, write_frame};
use psyche_core::digest::Sha256Digest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, BufReader};

const ENTRY_PROFILE: &str = "psyche.automation.worker-entry.v1";
/// Versioned terminal frame of each working-role lane.
pub const OUTCOME_PROFILE: &str = "psyche.automation.review-outcome.v1";
const MAX_TEXT: usize = 4096;

/// The fixed role of an installed worker binary.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Propose one bounded artifact from the signed input.
    Implementer,
    /// Approve or reject the retained proposal. Holds no grant.
    Reviewer,
}

impl Role {
    /// The role key as catalog v2 names it.
    pub fn key(self) -> &'static str {
        match self {
            Role::Implementer => "implementer",
            Role::Reviewer => "reviewer",
        }
    }
}

/// The first frame a worker sends, before the enclosing runtime sends any input.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    profile: String,
    role: Role,
    challenge: String,
}

impl Entry {
    /// Verifies the frame from the expected worker process for this fresh launch.
    pub fn matches(&self, role: Role, challenge: &str) -> bool {
        self.profile == ENTRY_PROFILE && self.role == role && self.challenge == challenge
    }
}

/// The complete bounded input with no ambient execution grants.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    /// Commitment to the original authenticated attempt and current assignment.
    pub assignment_digest: String,
    /// Exact signed UTF-8 text approved for this worker by the runtime.
    pub text: String,
    /// Digest of the proposal the implementer retained. Sent to the reviewer only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
}

/// Closed reasons for a terminal failure.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    /// The reviewer rejected the proposal.
    ReviewRejected,
}

/// The proposal a reviewer rejected.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failure {
    /// Why the lane failed.
    pub code: FailureCode,
    /// Digest of the rejected proposal.
    pub proposal_digest: String,
}

/// Versioned terminal frame bound to one assigned invocation. A rejection is a completed
/// observation. A worker that cannot complete writes no frame and exits nonzero.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Outcome {
    /// Frame version.
    pub profile: String,
    /// Terminal disposition.
    pub outcome: Disposition,
    /// Enrolled role that entered this assignment.
    pub role: Role,
    /// The original assignment commitment supplied via its private pipe.
    pub assignment_digest: String,
    /// Digest of the proposal: produced by the implementer, approved by the reviewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_digest: Option<String>,
    /// Digest taken from the implementer's immutable result on reviewer entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
    /// Present exactly when the disposition is failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "worker frame was refused")
}

fn digest(text: &str) -> String {
    let bytes = Sha256::digest(text.as_bytes());
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// Independently checks that the worker returned the one outcome its exact input implies.
pub fn validate(role: Role, input: &Input, outcome: &Outcome) -> io::Result<()> {
    if &evaluate(role, input)? != outcome {
        return Err(invalid());
    }
    Ok(())
}

fn evaluate(role: Role, input: &Input) -> io::Result<Outcome> {
    if input.text.len() > MAX_TEXT || Sha256Digest::parse(&input.assignment_digest).is_err() {
        return Err(invalid());
    }
    let proposal = digest(&input.text);
    let frame = |outcome, output_digest, failure| Outcome {
        profile: OUTCOME_PROFILE.to_owned(),
        outcome,
        role,
        assignment_digest: input.assignment_digest.clone(),
        output_digest,
        predecessor_digest: input.predecessor_digest.clone(),
        failure,
    };
    match (role, input.predecessor_digest.as_deref()) {
        (Role::Implementer, None) => Ok(frame(Disposition::Succeeded, Some(proposal), None)),
        // The reviewer derives the proposal from the signed input it received on its own.
        // A retained proposal that differs is not a verdict. It stays an incomplete
        // observation, and the reviewer writes no frame.
        (Role::Reviewer, Some(predecessor)) if predecessor == proposal => {
            if input.text.is_empty() {
                Ok(frame(
                    Disposition::Failed,
                    None,
                    Some(Failure {
                        code: FailureCode::ReviewRejected,
                        proposal_digest: proposal,
                    }),
                ))
            } else {
                Ok(frame(Disposition::Succeeded, Some(proposal), None))
            }
        }
        _ => Err(invalid()),
    }
}

/// Entry point for a standalone worker with a compile-time fixed role.
pub fn main(role: Role) -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let challenge = args.next().ok_or_else(invalid)?;
    if challenge.len() != 32
        || !challenge.bytes().all(|byte| byte.is_ascii_hexdigit())
        || args.next().is_some()
    {
        return Err(invalid());
    }
    let mut output = io::stdout().lock();
    write_frame(
        &mut output,
        &Entry {
            profile: ENTRY_PROFILE.to_owned(),
            role,
            challenge,
        },
    )?;
    let mut input = BufReader::new(io::stdin().lock());
    let frame: Input = read_frame(&mut input)?;
    if !input.fill_buf()?.is_empty() {
        return Err(invalid());
    }
    write_frame(&mut output, &evaluate(role, &frame)?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "fixed frames in unit tests")]
    use super::*;

    const ASSIGNMENT: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const OTHER: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

    fn input(text: &str, predecessor: Option<&str>) -> Input {
        Input {
            assignment_digest: ASSIGNMENT.to_owned(),
            text: text.to_owned(),
            predecessor_digest: predecessor.map(str::to_owned),
        }
    }

    #[test]
    fn the_proposal_is_the_signed_text_and_a_reviewer_approves_only_that_proposal() {
        let proposal = digest("public proposal");
        let proposed = evaluate(Role::Implementer, &input("public proposal", None)).unwrap();
        assert_eq!(
            serde_json::to_value(&proposed).unwrap(),
            serde_json::json!({
                "profile": OUTCOME_PROFILE, "outcome": "succeeded", "role": "implementer",
                "assignmentDigest": ASSIGNMENT, "outputDigest": proposal
            })
        );
        let review = input("public proposal", Some(&proposal));
        let approved = evaluate(Role::Reviewer, &review).unwrap();
        assert_eq!(
            serde_json::to_value(&approved).unwrap(),
            serde_json::json!({
                "profile": OUTCOME_PROFILE, "outcome": "succeeded", "role": "reviewer",
                "assignmentDigest": ASSIGNMENT, "outputDigest": proposal,
                "predecessorDigest": proposal
            })
        );
        validate(Role::Reviewer, &review, &approved).unwrap();
        // An implementer cannot approve, and its own frame is never a review.
        assert!(evaluate(Role::Implementer, &review).is_err());
        assert!(validate(Role::Reviewer, &review, &proposed).is_err());
        // A reviewer shown another proposal, or none, reaches no verdict.
        assert!(evaluate(Role::Reviewer, &input("public proposal", Some(OTHER))).is_err());
        assert!(evaluate(Role::Reviewer, &input("public proposal", None)).is_err());
    }

    #[test]
    fn only_an_empty_proposal_is_rejected() {
        let empty = digest("");
        let review = input("", Some(&empty));
        let rejected = evaluate(Role::Reviewer, &review).unwrap();
        assert_eq!(
            serde_json::to_value(&rejected).unwrap(),
            serde_json::json!({
                "profile": OUTCOME_PROFILE, "outcome": "failed", "role": "reviewer",
                "assignmentDigest": ASSIGNMENT, "predecessorDigest": empty,
                "failure": {"code": "review_rejected", "proposalDigest": empty}
            })
        );
        validate(Role::Reviewer, &review, &rejected).unwrap();
        // The implementer still proposes it. Only the reviewer decides.
        let proposed = evaluate(Role::Implementer, &input("", None)).unwrap();
        assert_eq!(proposed.outcome, Disposition::Succeeded);

        // A rejection the signed input does not imply, an approval it contradicts, a
        // crossed assignment and a crossed role are all refused rather than retained.
        let proposal = digest("public proposal");
        let other = input("public proposal", Some(&proposal));
        let approved = evaluate(Role::Reviewer, &other).unwrap();
        assert!(validate(Role::Reviewer, &other, &rejected).is_err());
        assert!(validate(Role::Reviewer, &review, &approved).is_err());
        let mut crossed = evaluate(Role::Reviewer, &review).unwrap();
        crossed.assignment_digest = OTHER.to_owned();
        assert!(validate(Role::Reviewer, &review, &crossed).is_err());
        assert!(validate(Role::Implementer, &review, &rejected).is_err());
    }

    #[test]
    fn frames_refuse_unknown_members_roles_and_dispositions() {
        for frame in [
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"cancelled","role":"reviewer","assignmentDigest":"{ASSIGNMENT}"}}"#
            ),
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"succeeded","role":"verifier","assignmentDigest":"{ASSIGNMENT}"}}"#
            ),
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"failed","role":"reviewer","assignmentDigest":"{ASSIGNMENT}","failure":{{"code":"expectation_mismatch","proposalDigest":"{OTHER}"}}}}"#
            ),
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"succeeded","role":"reviewer","assignmentDigest":"{ASSIGNMENT}","verdict":"approved"}}"#
            ),
        ] {
            let mut line = frame.into_bytes();
            line.push(b'\n');
            assert!(read_frame::<Outcome>(&mut line.as_slice()).is_err());
        }
        let oversized = input(&"x".repeat(MAX_TEXT + 1), None);
        assert!(evaluate(Role::Implementer, &oversized).is_err());
        let mut unbound = input("public proposal", None);
        unbound.assignment_digest = "sha256:short".to_owned();
        assert!(evaluate(Role::Implementer, &unbound).is_err());
    }
}
