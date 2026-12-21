//! Signed enrollment and descriptor of the experimental two-lane profile.
use super::*;

/// Opt-in invocation profile, shared with the producer's definition.
pub const PROFILE: &str = "coven.psyche.two-lane-digest.v1";
/// Distinct authority descriptor version.
pub const DESCRIPTOR_VERSION: &str = "sha256-then-verify.1";
/// Separately enrolled opt-in profile whose verifier also checks a signed expectation.
pub const OUTCOME_PROFILE: &str = "coven.psyche.two-lane-digest.v2";
/// Authority descriptor version of the outcome profile.
pub const OUTCOME_DESCRIPTOR_VERSION: &str = "sha256-then-verify.2";
/// Versioned terminal frame a worker of the outcome profile retains.
pub const WORKER_OUTCOME: &str = "psyche.automation.worker-outcome.v1";
/// Closed failure code of the outcome profile.
pub const EXPECTATION_MISMATCH: &str = "expectation_mismatch";
const RESULT: &str = "psyche.automation.two-lane-result.v1";
const OUTCOME_RESULT: &str = "psyche.automation.two-lane-result.v2";

/// Owner-enrolled identity and exact executable bytes of one worker.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Enrollment {
    /// Opaque stable worker identity assigned by the owner.
    pub id: String,
    /// Lowercase SHA-256 of executable bytes, with the algorithm prefix.
    pub executable_digest: String,
}

/// Exact digest and verifier worker identities selected by the installed host.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Workers {
    /// Worker allowed the original bounded read.
    pub digest: Enrollment,
    /// Worker allowed to verify only the retained input and result.
    pub verifier: Enrollment,
}

impl Workers {
    /// Verify the enrollment before computing descriptors or admitting either worker.
    pub fn validate(&self) -> Result<()> {
        let known_id = |id: &str| {
            (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._:".contains(&byte))
        };
        require(
            known_id(&self.digest.id)
                && known_id(&self.verifier.id)
                && self.digest.id != self.verifier.id
                && self.digest.executable_digest != self.verifier.executable_digest
                && [&self.digest, &self.verifier].into_iter().all(|worker| {
                    worker
                        .executable_digest
                        .strip_prefix("sha256:")
                        .and_then(lower_hex::<32>)
                        .is_some()
                }),
            Error::Grant,
        )
    }

    /// Descriptor commits the original read grant and the verifier's empty scope.
    pub fn descriptor(&self) -> Value {
        self.descriptor_for(PROFILE)
    }

    /// The same two grants under the named pair profile. Neither version widens a worker.
    pub fn descriptor_for(&self, profile: &str) -> Value {
        json!({
            "profile": profile,
            "runtime": "psyche",
            "operation": "sha256-then-verify",
            "maxTextBytes": 4096,
            "workers": [
                {
                    "role": "digest", "enrollment": self.digest,
                    "capabilities": ["analysis.read"],
                    "scopes": [{"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}]
                },
                {
                    "role":"verifier", "enrollment": self.verifier,
                    "capabilities": [], "scopes": []
                }
            ]
        })
    }

    /// Canonical digest of the fixed worker descriptor.
    pub fn descriptor_digest(&self) -> Result<String> {
        self.validate()?;
        wire_digest(&self.descriptor())
    }
}

fn known_digest(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .and_then(lower_hex::<32>)
        .is_some()
}

/// The exact receipt outcome a producer signs to settle the one deterministic failure.
/// It names no failure class. The producer keeps a closed class vocabulary for its own
/// attempts, and the verifier's partial failure already carries the cause.
pub(super) fn failed_receipt_outcome() -> Value {
    json!({
        "disposition": "failed",
        "partialFailures": [
            {"step": "verifier", "reason": EXPECTATION_MISMATCH, "recovered": false}
        ],
        "recoveryDisposition": "not_required"
    })
}

pub(super) fn request_profile(request: &Value) -> Result<&'static str> {
    if request.get("profile") == Some(&json!(OUTCOME_PROFILE)) {
        exact_keys(request, &["profile", "operation", "text", "expectedDigest"])?;
        require(
            request["operation"] == "sha256-then-verify"
                && request["expectedDigest"].as_str().is_some_and(known_digest),
            Error::Grant,
        )?;
        Ok(OUTCOME_PROFILE)
    } else if request.get("profile") == Some(&json!(role_catalog::PROFILE)) {
        require(role_catalog::is_request(request), Error::Invalid)?;
        Ok(role_catalog::PROFILE)
    } else if request.get("profile") == Some(&json!(role_review::PLACEMENT)) {
        require(role_review::placed_request(request), Error::Invalid)?;
        Ok(role_review::PLACEMENT)
    } else if request.get("profile") == Some(&json!(role_review::PROFILE)) {
        require(role_review::is_request(request), Error::Invalid)?;
        Ok(role_review::PROFILE)
    } else if request.get("profile").is_some() {
        exact_keys(request, &["profile", "operation", "text"])?;
        require(
            request["profile"] == PROFILE && request["operation"] == "sha256-then-verify",
            Error::Grant,
        )?;
        Ok(PROFILE)
    } else {
        exact_keys(request, &["operation", "text"])?;
        require(
            matches!(
                request["operation"].as_str(),
                Some("sha256" | "retention-report")
            ),
            Error::Grant,
        )?;
        Ok(super::PROFILE)
    }
}

pub(super) fn workers(value: &Value) -> Result<Workers> {
    let workers: Workers = serde_json::from_value(value.clone()).map_err(|_| Error::Invalid)?;
    workers.validate()?;
    Ok(workers)
}

impl Packet {
    /// The authenticated enrollment for a two-lane invocation.
    pub fn workers(&self) -> Option<&Workers> {
        self.workers.as_ref()
    }

    /// The signed expectation of the outcome profile. Absent for every other profile.
    pub fn expected_digest(&self) -> Option<&str> {
        self.expectation.as_deref()
    }

    /// The exact pair profile this packet was signed for.
    pub fn pair_profile(&self) -> Option<&'static str> {
        self.workers.as_ref().map(|_| {
            if self.expectation.is_some() {
                OUTCOME_PROFILE
            } else {
                PROFILE
            }
        })
    }

    /// Whether the signed request itself implies the verifier's terminal failure.
    pub fn pair_failed(&self) -> Result<bool> {
        Ok(match self.expected_digest() {
            Some(expected) => expected != format!("sha256:{}", hex_digest(self.input()?)),
            None => false,
        })
    }

    /// Whether a signed receipt outcome matches what this packet's result must be.
    pub(super) fn accepts_receipt_outcome(&self, outcome: &Value) -> Result<bool> {
        if self.role_review().is_some() {
            return self.accepts_review_receipt_outcome(outcome);
        }
        Ok(if self.pair_failed()? {
            outcome == &failed_receipt_outcome()
        } else {
            outcome["disposition"] == "succeeded"
        })
    }

    /// Correlation for the worker, including its inherited grant, original attempt and enrollment.
    pub fn assignment_digest(
        &self,
        execution_id: &str,
        verifier: bool,
        dependency: Option<&str>,
    ) -> Result<String> {
        if let Some(admitted) = self.role_catalog() {
            let role = if verifier { "verifier" } else { "digest" };
            return self.role_assignment_digest(admitted, execution_id, role, dependency);
        }
        let workers = self.workers().ok_or(Error::Grant)?;
        let profile = self.pair_profile().ok_or(Error::Grant)?;
        let descriptor = workers.descriptor_for(profile);
        let invocation = &self.value["invocation"];
        wire_digest(&json!({
            "profile": profile,
            "executionId": execution_id,
            "producerInstance": invocation["producerInstance"],
            "attemptId": invocation["attemptId"],
            "invocationKey": invocation["invocationKey"],
            "requestDigest": invocation["requestDigest"],
            "bindingDigest": invocation["bindingDigest"],
            "invocationDigest": invocation["integrity"]["value"],
            "worker": descriptor["workers"][usize::from(verifier)],
            "dependency": dependency
        }))
    }

    /// Builds the aggregate from actual observed and retained worker responses.
    pub fn pair_result(&self, id: &str, digest: &Value, verifier: &Value) -> Result<Value> {
        let request_digest = format!("sha256:{}", hex_digest(self.input()?));
        let mut result = self.result(id, &request_digest);
        if let Some(admitted) = self.role_catalog() {
            self.role_result(admitted, &mut result)?;
        } else if self.expected_digest().is_some() {
            let failed = self.pair_failed()?;
            result["profile"] = json!(OUTCOME_RESULT);
            result["outcome"] = json!(if failed { "failed" } else { "succeeded" });
            if failed {
                result["failedDependency"] = json!({
                    "role": "verifier",
                    "assignmentDigest": verifier["assignmentDigest"]
                });
            }
        } else {
            result["profile"] = json!(RESULT);
        }
        result["workers"] = json!([digest, verifier]);
        self.check_pair_result(id, &result)?;
        Ok(result)
    }

    /// Recomputes the outcome profile's aggregate from the signed packet. Only the two entry
    /// digests come from the retained observations.
    fn check_outcome_result(&self, id: &str, result: &Value, expectation: &str) -> Result<()> {
        let workers = result["workers"]
            .as_array()
            .filter(|workers| workers.len() == 2)
            .ok_or(Error::Conflict)?;
        let observed = format!("sha256:{}", hex_digest(self.input()?));
        let failed = self.pair_failed()?;
        let entry = |worker: &Value| -> Result<String> {
            let observation = text(worker, "entryDigest").map_err(|_| Error::Conflict)?;
            require(known_digest(observation), Error::Conflict)?;
            Ok(observation.to_owned())
        };
        let digest_lane = json!({
            "profile": WORKER_OUTCOME,
            "outcome": "succeeded",
            "role": "digest",
            "assignmentDigest": self.assignment_digest(id, false, None)?,
            "outputDigest": observed,
            "entryDigest": entry(&workers[0])?
        });
        require(workers[0] == digest_lane, Error::Conflict)?;
        let dependency = wire_digest(&digest_lane)?;
        let assignment = self.assignment_digest(id, true, Some(&dependency))?;
        let mut verifier_lane = json!({
            "profile": WORKER_OUTCOME,
            "outcome": if failed { "failed" } else { "succeeded" },
            "role": "verifier",
            "assignmentDigest": assignment,
            "predecessorDigest": observed,
            "entryDigest": entry(&workers[1])?
        });
        if failed {
            verifier_lane["failure"] = json!({
                "code": EXPECTATION_MISMATCH,
                "expectedDigest": expectation,
                "observedDigest": observed
            });
        } else {
            verifier_lane["outputDigest"] = json!(observed);
        }
        require(workers[1] == verifier_lane, Error::Conflict)?;
        let mut expected = self.result(id, &observed);
        expected["profile"] = json!(OUTCOME_RESULT);
        expected["outcome"] = verifier_lane["outcome"].clone();
        if failed {
            expected["failedDependency"] =
                json!({"role": "verifier", "assignmentDigest": assignment});
        }
        expected["workers"] = json!([digest_lane, verifier_lane]);
        require(result == &expected, Error::Conflict)
    }

    pub(super) fn check_pair_result(&self, id: &str, result: &Value) -> Result<()> {
        if let Some(expectation) = self.expected_digest() {
            return self.check_outcome_result(id, result, expectation);
        }
        let workers = result["workers"]
            .as_array()
            .filter(|workers| workers.len() == 2)
            .ok_or(Error::Conflict)?;
        let digest = format!("sha256:{}", hex_digest(self.input()?));
        let mut expected = self.result(id, &digest);
        match self.role_catalog() {
            Some(admitted) => self.role_result(admitted, &mut expected)?,
            None => expected["profile"] = json!(RESULT),
        }
        let first = &workers[0];
        let second = &workers[1];
        let first_digest = wire_digest(first)?;
        for (worker, verifier, dependency) in [
            (first, false, None),
            (second, true, Some(first_digest.as_str())),
        ] {
            let observation = text(worker, "entryDigest")?;
            require(
                observation
                    .strip_prefix("sha256:")
                    .and_then(lower_hex::<32>)
                    .is_some(),
                Error::Conflict,
            )?;
            let mut expected = json!({
                "role": if verifier { "verifier" } else { "digest" },
                "assignmentDigest": self.assignment_digest(id, verifier, dependency)?,
                "outputDigest": digest,
                "entryDigest": observation
            });
            if verifier {
                expected["predecessorDigest"] = json!(digest);
            }
            require(worker == &expected, Error::Conflict)?;
        }
        expected["workers"] = json!(workers);
        require(result == &expected, Error::Conflict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_profiles_keep_retention_separate_from_enrolled_workers() {
        for operation in ["sha256", "retention-report"] {
            assert_eq!(
                request_profile(&json!({"operation": operation, "text": ""})).unwrap(),
                super::super::PROFILE
            );
            assert!(
                request_profile(&json!({"profile": PROFILE, "operation": operation, "text": ""}))
                    .is_err()
            );
        }
        assert_eq!(
            request_profile(
                &json!({"profile": PROFILE, "operation": "sha256-then-verify", "text": ""})
            )
            .unwrap(),
            PROFILE
        );
        assert!(request_profile(&json!({"operation": "sha256-then-verify", "text": ""})).is_err());
        assert!(request_profile(&json!({"operation": "unknown", "text": ""})).is_err());
    }

    #[test]
    fn outcome_profile_requires_exactly_one_well_formed_signed_expectation() {
        let expected = format!("sha256:{}", "ab".repeat(32));
        let request = |profile: &str, operation: &str, expected: Value| json!({"profile": profile, "operation": operation, "text": "", "expectedDigest": expected});
        assert_eq!(
            request_profile(&request(
                OUTCOME_PROFILE,
                "sha256-then-verify",
                json!(expected)
            ))
            .unwrap(),
            OUTCOME_PROFILE
        );
        for refused in [
            // The original profile never carries an expectation.
            request(PROFILE, "sha256-then-verify", json!(expected)),
            request(OUTCOME_PROFILE, "sha256", json!(expected)),
            request(OUTCOME_PROFILE, "sha256-then-verify", json!("sha256:ab")),
            request(
                OUTCOME_PROFILE,
                "sha256-then-verify",
                json!(expected.to_uppercase()),
            ),
            request(OUTCOME_PROFILE, "sha256-then-verify", Value::Null),
            request(
                "coven.psyche.two-lane-digest.v3",
                "sha256-then-verify",
                json!(expected),
            ),
            json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": ""}),
            json!({"operation": "sha256", "text": "", "expectedDigest": expected}),
        ] {
            assert!(request_profile(&refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn both_profiles_commit_the_same_two_grants() {
        let workers = Workers {
            digest: Enrollment {
                id: "a".into(),
                executable_digest: format!("sha256:{}", "01".repeat(32)),
            },
            verifier: Enrollment {
                id: "b".into(),
                executable_digest: format!("sha256:{}", "02".repeat(32)),
            },
        };
        let original = workers.descriptor();
        let mut outcome = workers.descriptor_for(OUTCOME_PROFILE);
        assert_eq!(original["profile"], PROFILE);
        assert_eq!(outcome["profile"], OUTCOME_PROFILE);
        outcome["profile"] = json!(PROFILE);
        assert_eq!(outcome, original);
        assert_eq!(original["workers"][1]["capabilities"], json!([]));
        assert_eq!(original["workers"][1]["scopes"], json!([]));
    }
}
