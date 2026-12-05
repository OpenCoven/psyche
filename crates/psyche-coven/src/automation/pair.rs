//! Signed enrollment and descriptor of the experimental two-lane profile.
use super::*;

/// Opt-in invocation profile, shared with the producer's definition.
pub const PROFILE: &str = "coven.psyche.two-lane-digest.v1";
/// Distinct authority descriptor version.
pub const DESCRIPTOR_VERSION: &str = "sha256-then-verify.1";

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
        json!({
            "profile": PROFILE,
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

pub(super) fn request_profile(request: &Value) -> Result<&'static str> {
    if request.get("profile").is_some() {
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

    /// Correlation for the worker, including its inherited grant, original attempt and enrollment.
    pub fn assignment_digest(
        &self,
        execution_id: &str,
        verifier: bool,
        dependency: Option<&str>,
    ) -> Result<String> {
        let workers = self.workers().ok_or(Error::Grant)?;
        let descriptor = workers.descriptor();
        let invocation = &self.value["invocation"];
        wire_digest(&json!({
            "profile": PROFILE,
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
        result["profile"] = json!("psyche.automation.two-lane-result.v1");
        result["workers"] = json!([digest, verifier]);
        self.check_pair_result(id, &result)?;
        Ok(result)
    }

    pub(super) fn check_pair_result(&self, id: &str, result: &Value) -> Result<()> {
        let workers = result["workers"]
            .as_array()
            .filter(|workers| workers.len() == 2)
            .ok_or(Error::Conflict)?;
        let digest = format!("sha256:{}", hex_digest(self.input()?));
        let mut expected = self.result(id, &digest);
        expected["profile"] = json!("psyche.automation.two-lane-result.v1");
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
}
