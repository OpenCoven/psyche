//! Installed working-role lanes of `coven.psyche.role-catalog.v2` (#157).
//!
//! The implementer lane runs first and retains its proposal. The reviewer lane runs only
//! after that, under its own live admission, as a different enrollment. Each lane is
//! claimed in the lane ledger, which refuses a self-review and a review with no retained
//! proposal on its own. Nothing here settles an implementer result: the aggregate exists
//! only once the reviewer's frame over that exact proposal is retained.
use super::pair::{self, Installation};
use super::review_worker::{self as io_wire, Entry, Input, Outcome, Role};
use super::{Association, Error, LiveExchange, Packet, canonical_bytes};
use psyche_core::digest::digest;
use psyche_coven::automation::{Assignment, pair::Workers, role_catalog::Admitted, role_review};
use psyche_store::automation::lane::{self as db, Admission, Lane};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// Separate owner enrollment for `coven.psyche.role-catalog.v2`. No other key admits this
/// profile, and this key admits no other profile. Removing it is the rollback.
pub(super) const CONFIG_KEY: &str = "psyche.automation.role-catalog.v2";

/// The owner's enrollment: the exact enrollment the producer must sign, and the
/// executables of catalog v2's implementer and reviewer lanes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Configuration {
    enrollment: Value,
    implementer_executable: PathBuf,
    reviewer_executable: PathBuf,
}

/// An owner enrollment of the working roles, ready to install.
pub(super) struct Enrolled {
    /// The enrollment a packet must carry, compared exactly.
    pub(super) enrollment: Value,
    /// The two lanes in execution order: the implementer, then the reviewer.
    pub(super) lanes: pair::Configuration,
}

impl Configuration {
    /// Reads the enrollment as catalog v2's two lanes. An enrollment for another catalog,
    /// with a member no producer may sign, or without exactly one implementer and one
    /// reviewer on different enrollments and executables, enrolls nothing.
    pub(super) fn enrolled(self) -> Result<Enrolled, Error> {
        // A member no producer may sign, such as a worker's own grant, enrolls nothing.
        if !role_review::is_enrollment(&self.enrollment) {
            return Err(Error::Trust);
        }
        let catalog = self.enrollment["catalogDigest"].as_str();
        let supported = role_review::supported_catalogs();
        if !supported.iter().any(|pin| Some(pin.as_str()) == catalog) {
            return Err(Error::Trust);
        }
        let workers = self.enrollment["workers"].as_array().ok_or(Error::Trust)?;
        if workers.len() != 2 {
            return Err(Error::Trust);
        }
        let lane = |role: &str| {
            workers
                .iter()
                .find(|worker| worker["role"] == role)
                .map(|w| json!({"id": w["id"], "executableDigest": w["executableDigest"]}))
                .ok_or(Error::Trust)
        };
        // The installer has two ordered slots. Its validation also requires two different
        // identities and two different executables, so one binary never fills both.
        let slots: Workers = serde_json::from_value(json!({
            "digest": lane(role_review::IMPLEMENTER)?,
            "verifier": lane(role_review::REVIEWER)?
        }))
        .map_err(|_| Error::Trust)?;
        // An owner enrollment that cannot be installed is no enrollment, not a grant denial.
        slots.validate().map_err(|_| Error::Trust)?;
        Ok(Enrolled {
            enrollment: self.enrollment,
            lanes: pair::Configuration::ordered(
                slots,
                self.implementer_executable,
                self.reviewer_executable,
            ),
        })
    }
}

fn lane_key(admitted: &Admitted, role: Role) -> Result<Vec<u8>, Error> {
    // A lane is keyed by its signed descriptor entry: role, enrollment and exact grant.
    canonical_bytes(admitted.lane(role.key()).ok_or(Error::Trust)?).map_err(|_| Error::Host)
}

fn run_worker(
    binary: &Path,
    role: Role,
    input: &Input,
    claim: db::Claim,
    fresh: impl FnOnce() -> bool,
) -> Result<Value, Error> {
    let ((entered, entry), terminal) = pair::converse(
        binary,
        input,
        |frame, challenge| {
            let entry: Entry = serde_json::from_value(frame).map_err(|_| Error::Host)?;
            if !entry.matches(role, challenge) {
                return Err(Error::Host);
            }
            let entry_bytes = canonical_bytes(&entry).map_err(|_| Error::Host)?;
            Ok((claim.observe_entry(&entry_bytes)?, entry))
        },
        fresh,
    )?;
    // Only the frame the runtime recomputed from the signed input is retained. A verdict
    // the input does not imply is an incomplete observation, never an approval.
    let outcome: Outcome = serde_json::from_value(terminal).map_err(|_| Error::Host)?;
    io_wire::validate(role, input, &outcome).map_err(|_| Error::Host)?;
    let mut result = serde_json::to_value(outcome).map_err(|_| Error::Host)?;
    result["entryDigest"] = json!(digest(&entry).map_err(|_| Error::Host)?);
    let bytes = canonical_bytes(&result).map_err(|_| Error::Host)?;
    entered.retain(&bytes)?;
    Ok(result)
}

pub(super) fn launch(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    packet: &Packet,
    installation: &Installation,
    exchange: LiveExchange,
) -> Result<(), Error> {
    let admitted = packet.role_review().ok_or(Error::Trust)?;
    let bound = || Admission {
        admitted: &admitted.assignments,
        catalog: &admitted.catalog,
    };
    let [implementer, reviewer] = installation.executables();
    let text = std::str::from_utf8(packet.input()?).map_err(|_| Error::Host)?;
    let proposal_input = Input {
        assignment_digest: packet.review_assignment_digest(
            execution,
            role_review::IMPLEMENTER,
            None,
        )?,
        text: text.to_owned(),
        predecessor_digest: None,
    };
    let admission = pair::admit(
        exchange,
        packet,
        &Assignment {
            execution,
            role: role_review::IMPLEMENTER,
            digest: &proposal_input.assignment_digest,
            dependency: None,
        },
    )?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        Lane {
            role: role_review::IMPLEMENTER,
            enrollment: &lane_key(admitted, Role::Implementer)?,
        },
        bound(),
        None,
        fresh,
    )?;
    let proposal = run_worker(
        implementer,
        Role::Implementer,
        &proposal_input,
        claim,
        fresh,
    )?;
    let proposal_bytes = canonical_bytes(&proposal).map_err(|_| Error::Host)?;
    let proposal_frame = digest(&proposal).map_err(|_| Error::Host)?.to_string();
    let review_input = Input {
        assignment_digest: packet.review_assignment_digest(
            execution,
            role_review::REVIEWER,
            Some(&proposal_frame),
        )?,
        text: text.to_owned(),
        predecessor_digest: Some(
            proposal["outputDigest"]
                .as_str()
                .ok_or(Error::Host)?
                .to_owned(),
        ),
    };
    // The implementer's admission ended with its retained proposal. The reviewer needs
    // its own, bound to that exact proposal.
    let admission = pair::admit(
        exchange,
        packet,
        &Assignment {
            execution,
            role: role_review::REVIEWER,
            digest: &review_input.assignment_digest,
            dependency: Some(&proposal_frame),
        },
    )?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        Lane {
            role: role_review::REVIEWER,
            enrollment: &lane_key(admitted, Role::Reviewer)?,
        },
        bound(),
        Some(&proposal_bytes),
        fresh,
    )?;
    run_worker(reviewer, Role::Reviewer, &review_input, claim, fresh)?;
    Ok(())
}

pub(super) enum Observation {
    Incomplete,
    Proposal(Value),
    Reviewed(Value),
}

/// The aggregate of the two retained lane frames. Absent until both are retained: a
/// retained proposal alone is not a result.
pub(super) fn result(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    packet: &Packet,
) -> Result<Observation, Error> {
    let admitted = packet.role_review().ok_or(Error::Trust)?;
    let retained = |role: Role| -> Result<Option<Value>, Error> {
        let key = lane_key(admitted, role)?;
        let lane = Lane {
            role: role.key(),
            enrollment: &key,
        };
        let Some(evidence) = db::lookup(dir, execution, association, lane)? else {
            return Ok(None);
        };
        let (Some(entry), Some(result)) = (evidence.entry, evidence.result) else {
            return Ok(None);
        };
        let entry = super::strict_json(&entry).map_err(|_| Error::Host)?;
        let result = super::strict_json(&result).map_err(|_| Error::Host)?;
        if result["entryDigest"] != json!(digest(&entry).map_err(|_| Error::Host)?) {
            return Err(Error::Host);
        }
        Ok(Some(result))
    };
    match (retained(Role::Implementer)?, retained(Role::Reviewer)?) {
        (Some(proposal), Some(review)) => Ok(Observation::Reviewed(
            packet.review_result(execution, &proposal, &review)?,
        )),
        (Some(proposal), None) => Ok(Observation::Proposal(proposal)),
        _ => Ok(Observation::Incomplete),
    }
}

/// Project only authenticated lookup evidence. The signed input can be known even
/// when neither worker entered. Never infer an observed proposal from that input.
pub(super) fn inspection(packet: &Packet, observed: &Value) -> Result<Value, Error> {
    let mut view = json!({
        "profile": "psyche.automation.review-inspection.v1",
        "status": observed["status"],
        "executionId": observed["executionId"],
        "attemptId": packet.identity()?.2,
        "requestDigest": packet.request_digest()?,
        "reviewRule": "nonempty_signed_text",
    });
    match observed["status"].as_str() {
        Some("indeterminate") => {
            if let Some(proposal) = observed.get("proposal") {
                view["proposalDigest"] = proposal["outputDigest"].clone();
                view["implementerAssignment"] = proposal["assignmentDigest"].clone();
            }
            return Ok(view);
        }
        Some("verified") => view["receiptId"] = observed["receiptId"].clone(),
        Some("result_available") => (),
        _ => return Err(Error::Host),
    }
    // Lookup checked both retained frames, their dependency and any receipt.
    let result = &observed["result"];
    view["resultProfile"] = result["profile"].clone();
    view["admittedDigest"] = result["admittedDigest"].clone();
    view["proposalDigest"] = result["workers"][0]["outputDigest"].clone();
    view["implementerAssignment"] = result["workers"][0]["assignmentDigest"].clone();
    view["reviewerAssignment"] = result["workers"][1]["assignmentDigest"].clone();
    view["reviewOutcome"] = result["workers"][1]["outcome"].clone();
    Ok(view)
}
