//! Admission and results of the experimental `coven.psyche.role-catalog.v2`
//! profile (#157): the working roles `implementer` and `reviewer`.
//!
//! The profile admits exactly catalog v2 and runs one operation,
//! `propose-then-review`. Admission is the role-catalog admission of
//! [`super::role_catalog`], under this profile's own names. Neither profile
//! admits the other's catalog, request or enrollment.
//!
//! The operation is deterministic, so a consumer can recompute its result from
//! the signed request alone (owner decision on #157):
//!
//! - The implementer's proposal is the signed text, verbatim.
//! - The reviewer approves the proposal exactly when it is not empty. It
//!   rejects an empty proposal, and that rejection is its terminal `failed`
//!   outcome with the code [`REVIEW_REJECTED`].
//!
//! The aggregate succeeds only when the reviewer approved the proposal's exact
//! digest. A rejection fails the aggregate and names the reviewer as the
//! failed dependency. Nothing here verifies signatures, reserves an attempt or
//! dispatches a worker.

use std::sync::OnceLock;

use psyche_core::contracts::role::{ResolvedCatalog, RoleCatalog, RoleDefinition};
use psyche_core::digest::Sha256Digest;
use serde_json::{Value, json};

use super::role_catalog::{Admitted, Refusal, Spec, admit_under, request_pin};
use super::{Error, Packet, Result, hex_digest, lower_hex, require, text, wire_digest};

/// Opt-in invocation profile, shared with the producer's definition.
pub const PROFILE: &str = "coven.psyche.role-catalog.v2";
/// Authority descriptor version of this profile.
pub const DESCRIPTOR_VERSION: &str = "role-catalog.2";
/// Result profile of an execution under this profile.
pub const RESULT: &str = "psyche.automation.role-catalog-result.v2";
/// Versioned terminal frame each lane of this profile retains.
pub const LANE_OUTCOME: &str = "psyche.automation.review-outcome.v1";
/// Closed failure code of this profile: the reviewer rejected the proposal.
pub const REVIEW_REJECTED: &str = "review_rejected";
/// The lane that proposes.
pub const IMPLEMENTER: &str = "implementer";
/// The lane that gates the proposal.
pub const REVIEWER: &str = "reviewer";
/// The only operation catalog v2 composes.
const OPERATION: &str = "propose-then-review";

const CATALOG_V2: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/catalog.v2.json");
const IMPLEMENTER_V1: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/roles/implementer.v1.json");
const REVIEWER_V1: &[u8] =
    include_bytes!("../../../../profiles/orchestration-roles/roles/reviewer.v1.json");

/// Signed familiar placement over the unchanged working catalog.
pub const PLACEMENT: &str = "coven.psyche.role-catalog.v3";
static V3: Spec = Spec {
    profile: PLACEMENT,
    operation: OPERATION,
    catalog: catalog_v2,
};

pub(super) fn placed_request(request: &Value) -> bool {
    request_pin(&V3, request).is_ok()
}

pub(super) fn placed(
    request: &Value,
    enrollment: &Value,
    granted: &[String],
) -> std::result::Result<Admitted, Refusal> {
    admit_under(&V3, request, enrollment, granted)
}

static V2: Spec = Spec {
    profile: PROFILE,
    operation: OPERATION,
    catalog: catalog_v2,
};

/// The embedded catalog v2. If it ever failed to resolve, no catalog would be
/// supported and every request would be refused: admission fails closed.
fn catalog_v2() -> Option<&'static ResolvedCatalog> {
    static CATALOG: OnceLock<Option<ResolvedCatalog>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let mut definitions = Vec::new();
            for bytes in [IMPLEMENTER_V1, REVIEWER_V1] {
                definitions.push(RoleDefinition::decode_canonical(bytes).ok()?);
            }
            RoleCatalog::decode_canonical(CATALOG_V2)
                .ok()?
                .resolve(&definitions)
                .ok()
        })
        .as_ref()
}

/// Whether an owner enrollment has exactly the members a producer may sign. A host must
/// enroll nothing for any other value, such as a worker that carries its own grant,
/// instead of advertising an enrollment no packet can be admitted under.
pub fn is_enrollment(enrollment: &Value) -> bool {
    super::role_catalog::is_enrollment(enrollment)
}

/// The catalogs Psyche admits under this profile, for the host to advertise.
pub fn supported_catalogs() -> Vec<Sha256Digest> {
    catalog_v2()
        .map(|catalog| catalog.catalog_digest().clone())
        .into_iter()
        .collect()
}

/// Admits a request of this profile, its signed enrollment and the capabilities the signed
/// execution binding grants the attempt. The admitted set names exactly one implementer and
/// one reviewer, on different enrollments.
pub fn admit(
    request: &Value,
    enrollment: &Value,
    granted: &[String],
) -> std::result::Result<Admitted, Refusal> {
    let admitted = admit_under(&V2, request, enrollment, granted)?;
    // The executor runs exactly these two lanes. Admission already refused any other set.
    if admitted.assignments.assignments.len() != 2
        || admitted.lane(IMPLEMENTER).is_none()
        || admitted.lane(REVIEWER).is_none()
    {
        return Err(Refusal::Invalid);
    }
    Ok(admitted)
}

/// Whether a request is exactly this profile's shape, for the signed packet path.
pub(super) fn is_request(request: &Value) -> bool {
    request_pin(&V2, request).is_ok()
}

/// The exact receipt outcome a producer signs to settle a rejection. It names the
/// reviewer's step and this profile's one failure code, and no failure class.
pub(super) fn rejected_receipt_outcome() -> Value {
    json!({
        "disposition": "failed",
        "partialFailures": [
            {"step": REVIEWER, "reason": REVIEW_REJECTED, "recovered": false}
        ],
        "recoveryDisposition": "not_required"
    })
}

impl Packet {
    /// The admitted workers of a `coven.psyche.role-catalog.v2` packet. Absent for every
    /// other profile.
    pub fn role_review(&self) -> Option<&Admitted> {
        self.role_review.as_ref()
    }

    /// Digest of the proposal the signed request implies: the signed text, verbatim.
    pub fn proposal_digest(&self) -> Result<String> {
        Ok(format!("sha256:{}", hex_digest(self.input()?)))
    }

    /// Whether the signed request itself implies the reviewer's rejection.
    pub fn review_rejected(&self) -> Result<bool> {
        Ok(self.input()?.is_empty())
    }

    /// Whether a signed receipt outcome matches what this packet's result must be.
    pub(super) fn accepts_review_receipt_outcome(&self, outcome: &Value) -> Result<bool> {
        Ok(if self.review_rejected()? {
            outcome == &rejected_receipt_outcome()
        } else {
            outcome["disposition"] == "succeeded"
        })
    }

    /// Correlation for one lane of this profile: its signed descriptor entry, the original
    /// attempt, the catalog and the bound admitted set.
    pub fn review_assignment_digest(
        &self,
        execution_id: &str,
        role: &str,
        dependency: Option<&str>,
    ) -> Result<String> {
        let admitted = self.role_review().ok_or(Error::Grant)?;
        require(role == IMPLEMENTER || role == REVIEWER, Error::Grant)?;
        self.role_assignment_digest(admitted, execution_id, role, dependency)
    }

    /// The two lane frames and the aggregate this packet's result must be. Only the two
    /// entry digests come from the retained observations.
    fn expected_review(&self, id: &str, entries: [&str; 2]) -> Result<Value> {
        let admitted = self.role_review().ok_or(Error::Grant)?;
        let proposal = self.proposal_digest()?;
        let rejected = self.review_rejected()?;
        let implementer = json!({
            "profile": LANE_OUTCOME,
            "outcome": "succeeded",
            "role": IMPLEMENTER,
            "assignmentDigest": self.review_assignment_digest(id, IMPLEMENTER, None)?,
            "outputDigest": proposal,
            "entryDigest": entries[0]
        });
        let dependency = wire_digest(&implementer)?;
        let assignment = self.review_assignment_digest(id, REVIEWER, Some(&dependency))?;
        let mut reviewer = json!({
            "profile": LANE_OUTCOME,
            "outcome": if rejected { "failed" } else { "succeeded" },
            "role": REVIEWER,
            "assignmentDigest": assignment,
            "predecessorDigest": proposal,
            "entryDigest": entries[1]
        });
        if rejected {
            reviewer["failure"] = json!({"code": REVIEW_REJECTED, "proposalDigest": proposal});
        } else {
            reviewer["outputDigest"] = json!(proposal);
        }
        let mut expected = self.result(id, &proposal);
        expected["profile"] = if admitted.spec.profile == PLACEMENT {
            let p = admitted
                .assignments
                .familiar_selections
                .as_ref()
                .ok_or(Error::Grant)?;
            require(
                p.consistent(&admitted.assignments.assignments),
                Error::Grant,
            )?;
            json!("psyche.automation.role-catalog-result.v3")
        } else {
            json!(RESULT)
        };
        expected["catalogDigest"] = json!(admitted.catalog.catalog_digest().as_str());
        expected["admittedDigest"] = json!(admitted.admitted_digest()?.as_str());
        expected["outcome"] = reviewer["outcome"].clone();
        if rejected {
            expected["failedDependency"] =
                json!({"role": REVIEWER, "assignmentDigest": assignment});
        }
        expected["workers"] = json!([implementer, reviewer]);
        Ok(expected)
    }

    /// Builds the aggregate from the two retained lane frames. It succeeds only when the
    /// reviewer approved the implementer's exact proposal digest.
    pub fn review_result(&self, id: &str, implementer: &Value, reviewer: &Value) -> Result<Value> {
        let entry = |lane: &Value| -> Result<String> {
            let observation = text(lane, "entryDigest").map_err(|_| Error::Conflict)?;
            require(
                observation
                    .strip_prefix("sha256:")
                    .and_then(lower_hex::<32>)
                    .is_some(),
                Error::Conflict,
            )?;
            Ok(observation.to_owned())
        };
        let (first, second) = (entry(implementer)?, entry(reviewer)?);
        let expected = self.expected_review(id, [&first, &second])?;
        require(
            &expected["workers"][0] == implementer && &expected["workers"][1] == reviewer,
            Error::Conflict,
        )?;
        Ok(expected)
    }

    /// Recomputes this profile's aggregate from the signed packet.
    pub(super) fn check_review_result(&self, id: &str, result: &Value) -> Result<()> {
        let workers = result["workers"]
            .as_array()
            .filter(|workers| workers.len() == 2)
            .ok_or(Error::Conflict)?;
        require(
            &self.review_result(id, &workers[0], &workers[1])? == result,
            Error::Conflict,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signed_packet_path_recognizes_exactly_this_request_shape() {
        let pin = supported_catalogs()[0].as_str().to_owned();
        let mut request =
            json!({"profile": PROFILE, "operation": OPERATION, "text": "x", "catalogDigest": pin});
        assert_eq!(super::super::pair::request_profile(&request), Ok(PROFILE));
        // Neither role-catalog profile runs the other's operation.
        request["operation"] = json!("sha256-then-verify");
        assert!(super::super::pair::request_profile(&request).is_err());
        request["operation"] = json!(OPERATION);
        request["profile"] = json!(super::super::role_catalog::PROFILE);
        assert!(super::super::pair::request_profile(&request).is_err());
        request["profile"] = json!(PROFILE);
        request["expectedDigest"] = json!(pin);
        assert!(super::super::pair::request_profile(&request).is_err());
    }

    #[test]
    fn the_embedded_catalog_is_catalog_v2() {
        assert_eq!(
            supported_catalogs()[0].as_str(),
            "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1"
        );
        assert!(
            super::super::role_catalog::supported_catalogs()
                .iter()
                .all(|pin| pin != &supported_catalogs()[0])
        );
    }
}
