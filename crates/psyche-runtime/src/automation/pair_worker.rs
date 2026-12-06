//! Closed stdio protocol for the two separately installed digest workers.
use psyche_core::{contracts::strict_json, digest::Sha256Digest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, BufReader, Read, Write};

const ENTRY_PROFILE: &str = "psyche.automation.worker-entry.v1";
/// Versioned terminal frame of the outcome profile.
pub const OUTCOME_PROFILE: &str = "psyche.automation.worker-outcome.v1";
const MAX_FRAME: u64 = 32 * 1024;
const MAX_TEXT: usize = 4096;

/// The fixed role of an installed worker binary.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Hash the exact signed input.
    Digest,
    /// Compare independently computed digest to the retained predecessor digest.
    Verifier,
}

/// A first frame sent from the worker before enclosing runtime sends any input.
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
    /// Digest produced and retained by the first worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
    /// Requests the versioned outcome frame. Absent for the original profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome_profile: Option<String>,
    /// Digest the owner signed as the expected result. Sent to the verifier only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_digest: Option<String>,
}

/// Closed terminal dispositions a worker may report.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    /// The worker produced its assigned result.
    Succeeded,
    /// The worker completed and its assigned check did not hold.
    Failed,
}

/// Closed reasons for a terminal failure.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    /// The independently computed digest differs from the signed expectation.
    ExpectationMismatch,
}

/// Both sides of the comparison that failed.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failure {
    /// Why the worker failed.
    pub code: FailureCode,
    /// Digest the owner signed.
    pub expected_digest: String,
    /// Digest this worker computed.
    pub observed_digest: String,
}

/// Versioned terminal frame bound to one assigned invocation. A failure is a completed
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
    /// Digest computed by a worker that succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_digest: Option<String>,
    /// Digest taken from the immutable first worker's result on verifier entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
    /// Present exactly when the disposition is failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// Actual worker response bound to its one assigned invocation.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Output {
    /// Enrolled role that entered this assignment.
    pub role: Role,
    /// The original assignment commitment supplied via its private pipe.
    pub assignment_digest: String,
    /// Digest computed independently by this worker.
    pub output_digest: String,
    /// Digest taken from the immutable first worker's result on verifier entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "worker frame was refused")
}

fn digest(text: &str) -> String {
    let bytes = Sha256::digest(text.as_bytes());
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// Reads one size-bounded JSON line and rejects duplicate fields and noncanonical shapes.
pub fn read_frame<T: for<'de> Deserialize<'de>>(input: &mut impl BufRead) -> io::Result<T> {
    let mut bytes = Vec::new();
    input.take(MAX_FRAME + 1).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 > MAX_FRAME || bytes.last() != Some(&b'\n') {
        return Err(invalid());
    }
    let value = strict_json(&bytes).map_err(|_| invalid())?;
    serde_json::from_value(value).map_err(|_| invalid())
}

/// Writes a size-bounded JSON line.
pub fn write_frame(output: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(frame).map_err(|_| invalid())?;
    if bytes.len() as u64 >= MAX_FRAME {
        return Err(invalid());
    }
    output.write_all(&bytes)?;
    output.write_all(b"\n")?;
    output.flush()
}

/// Independently checks that the worker returned the expected response for the exact input.
pub fn validate(role: Role, input: &Input, output: &Output) -> io::Result<()> {
    if &evaluate(role, input)? != output {
        return Err(invalid());
    }
    Ok(())
}

/// Independently checks that the worker returned the one outcome its exact input implies.
pub fn validate_outcome(role: Role, input: &Input, outcome: &Outcome) -> io::Result<()> {
    if &evaluate_outcome(role, input)? != outcome {
        return Err(invalid());
    }
    Ok(())
}

fn evaluate_outcome(role: Role, input: &Input) -> io::Result<Outcome> {
    if input.text.len() > MAX_TEXT
        || Sha256Digest::parse(&input.assignment_digest).is_err()
        || input.outcome_profile.as_deref() != Some(OUTCOME_PROFILE)
    {
        return Err(invalid());
    }
    let observed = digest(&input.text);
    let frame = |outcome, output_digest, failure| Outcome {
        profile: OUTCOME_PROFILE.to_owned(),
        outcome,
        role,
        assignment_digest: input.assignment_digest.clone(),
        output_digest,
        predecessor_digest: input.predecessor_digest.clone(),
        failure,
    };
    match (
        role,
        input.predecessor_digest.as_deref(),
        input.expected_digest.as_deref(),
    ) {
        (Role::Digest, None, None) => Ok(frame(Disposition::Succeeded, Some(observed), None)),
        // A predecessor that differs from this worker's own digest is not a verdict on the
        // signed expectation. It stays an incomplete observation.
        (Role::Verifier, Some(predecessor), Some(expected))
            if predecessor == observed && Sha256Digest::parse(expected).is_ok() =>
        {
            if expected == observed {
                Ok(frame(Disposition::Succeeded, Some(observed), None))
            } else {
                Ok(frame(
                    Disposition::Failed,
                    None,
                    Some(Failure {
                        code: FailureCode::ExpectationMismatch,
                        expected_digest: expected.to_owned(),
                        observed_digest: observed,
                    }),
                ))
            }
        }
        _ => Err(invalid()),
    }
}

fn evaluate(role: Role, input: &Input) -> io::Result<Output> {
    if input.text.len() > MAX_TEXT
        || Sha256Digest::parse(&input.assignment_digest).is_err()
        || input.outcome_profile.is_some()
        || input.expected_digest.is_some()
    {
        return Err(invalid());
    }
    let output_digest = digest(&input.text);
    match (role, input.predecessor_digest.as_deref()) {
        (Role::Digest, None) => {}
        (Role::Verifier, Some(expected)) if expected == output_digest => {}
        _ => return Err(invalid()),
    }
    Ok(Output {
        role,
        assignment_digest: input.assignment_digest.clone(),
        output_digest,
        predecessor_digest: input.predecessor_digest.clone(),
    })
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
    if frame.outcome_profile.is_some() {
        write_frame(&mut output, &evaluate_outcome(role, &frame)?)
    } else {
        write_frame(&mut output, &evaluate(role, &frame)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "fixed frames in unit tests")]
    use super::*;

    const ASSIGNMENT: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const OTHER: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

    fn input(predecessor: Option<&str>, expected: Option<&str>, versioned: bool) -> Input {
        Input {
            assignment_digest: ASSIGNMENT.to_owned(),
            text: "public bytes".to_owned(),
            predecessor_digest: predecessor.map(str::to_owned),
            outcome_profile: versioned.then(|| OUTCOME_PROFILE.to_owned()),
            expected_digest: expected.map(str::to_owned),
        }
    }

    #[test]
    fn original_frames_are_unchanged_and_refuse_outcome_fields() {
        let observed = digest("public bytes");
        let original = input(None, None, false);
        assert_eq!(
            serde_json::to_string(&original).unwrap(),
            format!(r#"{{"assignmentDigest":"{ASSIGNMENT}","text":"public bytes"}}"#)
        );
        let output = evaluate(Role::Digest, &original).unwrap();
        assert_eq!(
            serde_json::to_string(&output).unwrap(),
            format!(
                r#"{{"role":"digest","assignmentDigest":"{ASSIGNMENT}","outputDigest":"{observed}"}}"#
            )
        );
        // The original protocol never answers a versioned or expectation-bearing input.
        assert!(evaluate(Role::Digest, &input(None, None, true)).is_err());
        assert!(
            evaluate(
                Role::Verifier,
                &input(Some(&observed), Some(&observed), false)
            )
            .is_err()
        );
        // A verifier whose predecessor differs still completes nothing.
        assert!(evaluate(Role::Verifier, &input(Some(OTHER), None, false)).is_err());
    }

    #[test]
    fn only_a_signed_expectation_mismatch_is_a_terminal_failure() {
        let observed = digest("public bytes");
        let digest_lane = evaluate_outcome(Role::Digest, &input(None, None, true)).unwrap();
        assert_eq!(digest_lane.outcome, Disposition::Succeeded);
        assert_eq!(
            digest_lane.output_digest.as_deref(),
            Some(observed.as_str())
        );

        let matched = input(Some(&observed), Some(&observed), true);
        let succeeded = evaluate_outcome(Role::Verifier, &matched).unwrap();
        assert_eq!(succeeded.outcome, Disposition::Succeeded);
        assert!(succeeded.failure.is_none());

        let mismatched = input(Some(&observed), Some(OTHER), true);
        let failed = evaluate_outcome(Role::Verifier, &mismatched).unwrap();
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            serde_json::json!({
                "profile": OUTCOME_PROFILE, "outcome": "failed", "role": "verifier",
                "assignmentDigest": ASSIGNMENT, "predecessorDigest": observed,
                "failure": {"code": "expectation_mismatch", "expectedDigest": OTHER,
                            "observedDigest": observed}
            })
        );
        validate_outcome(Role::Verifier, &mismatched, &failed).unwrap();

        // A failure the signed input does not imply, a success it contradicts, a crossed
        // assignment and a crossed role are all refused rather than retained.
        assert!(validate_outcome(Role::Verifier, &matched, &failed).is_err());
        assert!(validate_outcome(Role::Verifier, &mismatched, &succeeded).is_err());
        let mut crossed = evaluate_outcome(Role::Verifier, &mismatched).unwrap();
        crossed.assignment_digest = OTHER.to_owned();
        assert!(validate_outcome(Role::Verifier, &mismatched, &crossed).is_err());
        assert!(validate_outcome(Role::Digest, &mismatched, &failed).is_err());

        // Inputs that cannot yield a verdict leave no frame at all.
        for incomplete in [
            input(Some(OTHER), Some(OTHER), true),
            input(Some(&observed), None, true),
            input(None, Some(OTHER), true),
            input(Some(&observed), Some("sha256:short"), true),
            input(Some(&observed), Some(OTHER), false),
        ] {
            assert!(evaluate_outcome(Role::Verifier, &incomplete).is_err());
        }
        assert!(evaluate_outcome(Role::Digest, &input(None, Some(OTHER), true)).is_err());
    }

    #[test]
    fn outcome_frames_refuse_unknown_members_and_dispositions() {
        for frame in [
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"cancelled","role":"verifier","assignmentDigest":"{ASSIGNMENT}"}}"#
            ),
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"failed","role":"verifier","assignmentDigest":"{ASSIGNMENT}","failure":{{"code":"timeout","expectedDigest":"{OTHER}","observedDigest":"{OTHER}"}}}}"#
            ),
            format!(
                r#"{{"profile":"{OUTCOME_PROFILE}","outcome":"failed","role":"verifier","assignmentDigest":"{ASSIGNMENT}","detail":"extra"}}"#
            ),
        ] {
            let mut line = frame.into_bytes();
            line.push(b'\n');
            assert!(read_frame::<Outcome>(&mut line.as_slice()).is_err());
        }
    }
}
