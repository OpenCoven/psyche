//! Owner-pinned, offline verification of the bounded Coven automation profile.
mod admission;
pub mod pair;
pub mod protected;
mod retention;
pub mod role_catalog;
pub mod role_review;
mod schema;
mod terminal;

use psyche_core::{contracts::strict_json, digest::canonical_bytes};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

pub use admission::{
    Assignment, Challenge, LIVE_PROFILE, Permit, STOP_PROFILE, WORKER_PROFILE, WorkerPermit,
    WorkerStop,
};
pub use terminal::{DispatchIdentity, Terminal};

/// Producer-owned signed invocation profile.
pub const PROFILE: &str = "coven.psyche.invocation.v1";
/// Opt-in configuration and invocation audience.
pub const AUDIENCE: &str = "psyche.automation.v1";
const BINDING_DOMAIN: &str = "opencoven:coven-automations-authority-binding:v1";
const INVOCATION_DOMAIN: &str = "opencoven:coven-psyche-invocation:v1";
const RECEIPT_DOMAIN: &str = "opencoven:coven-automations-authority-receipt-evidence:v1";
const CORRELATION: [&str; 8] = [
    "automationId",
    "automationRevision",
    "definitionDigest",
    "occurrenceId",
    "occurrenceFenceGeneration",
    "runId",
    "attemptId",
    "attemptNumber",
];

/// Stable, payload-free refusals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// Ill-formed, unknown or out-of-profile packet.
    #[error("invalid_packet")]
    Invalid,
    /// A producer pin is absent, revoked, ambiguous or outside its validity.
    #[error("untrusted_producer")]
    Trust,
    /// Signature or covered digest mismatch.
    #[error("invalid_signature")]
    Signature,
    /// Signed grant does not authorize this bounded operation.
    #[error("grant_denied")]
    Grant,
    /// Claimed identities, result or commitment disagree.
    #[error("correlation_conflict")]
    Conflict,
    /// Admission window has closed.
    #[error("grant_expired")]
    Expired,
}
type Result<T> = std::result::Result<T, Error>;

/// Explicit trust set supplied by the local owner.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trust {
    /// Whether previously unseen attempts may reserve a digest execution.
    #[serde(default = "enabled", rename = "allowFresh")]
    pub allow_fresh: bool,
    /// Opt in to new retention-report executions on this local installation.
    #[serde(default, rename = "allowRetentionReport")]
    pub allow_retention_report: bool,
    /// Current and historical public producer pins.
    pub pins: Vec<Pin>,
}

fn enabled() -> bool {
    true
}

/// Public verification material exported independently from the producer's owner-local key store.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    producer_instance: String,
    role: String,
    key_id: String,
    proof_ref: String,
    public_key_der_hex: String,
    valid_from: String,
    valid_until: Option<String>,
    revoked_at: Option<String>,
}

fn parse_time(s: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(s, &Rfc3339).map_err(|_| Error::Invalid)
}
fn time_field(v: &Value) -> Result<OffsetDateTime> {
    parse_time(v.as_str().ok_or(Error::Invalid)?)
}
fn require(condition: bool, error: Error) -> Result<()> {
    if condition { Ok(()) } else { Err(error) }
}
fn canonical<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    canonical_bytes(v).map_err(|_| Error::Invalid)
}
fn hex_digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn digest_value(value: &str) -> Value {
    json!({"algorithm":"sha256","canonicalization":"jcs-rfc8785","value":value})
}
fn wire_digest(v: &Value) -> Result<String> {
    Ok(format!("sha256:{}", hex_digest(&canonical(v)?)))
}
fn exact_keys(v: &Value, keys: &[&str]) -> Result<()> {
    require(
        v.as_object()
            .is_some_and(|o| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k))),
        Error::Invalid,
    )
}
fn text<'a>(v: &'a Value, field: &str) -> Result<&'a str> {
    v[field].as_str().ok_or(Error::Invalid)
}

impl Pin {
    fn valid_at(&self, at: OffsetDateTime) -> Result<()> {
        require(
            self.role == "dispatch-authority"
                && self.revoked_at.is_none()
                && at >= parse_time(&self.valid_from)?
                && self
                    .valid_until
                    .as_deref()
                    .map(parse_time)
                    .transpose()?
                    .is_none_or(|end| at < end),
            Error::Trust,
        )
    }
    fn verify(&self, v: &Value, domain: &str) -> Result<()> {
        let auth = &v["authentication"];
        exact_keys(
            auth,
            &["method", "keyId", "proofRef", "signedDigest", "signature"],
        )?;
        require(
            auth["method"] == "ed25519"
                && auth["keyId"] == self.key_id
                && auth["proofRef"] == self.proof_ref,
            Error::Trust,
        )?;
        let public = self
            .public_key_der_hex
            .strip_prefix("302a300506032b6570032100")
            .ok_or(Error::Trust)?;
        let key = lower_hex::<32>(public).ok_or(Error::Trust)?;
        let signature = lower_hex::<64>(text(auth, "signature")?).ok_or(Error::Signature)?;
        let mut body = v.clone();
        let obj = body.as_object_mut().ok_or(Error::Invalid)?;
        obj.remove("authentication");
        obj.remove("integrity");
        let digest = Sha256::new()
            .chain_update(domain)
            .chain_update([0])
            .chain_update(canonical(&body)?)
            .finalize();
        let hex = hex::encode(digest);
        require(
            v["integrity"] == digest_value(&hex) && auth["signedDigest"] == hex,
            Error::Signature,
        )?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&digest, &signature)
            .map_err(|_| Error::Signature)
    }
}

fn lower_hex<const N: usize>(value: &str) -> Option<[u8; N]> {
    if value.len() != N * 2
        || value
            .bytes()
            .any(|b| !b.is_ascii_hexdigit() || b.is_ascii_uppercase())
    {
        return None;
    }
    let mut decoded = [0; N];
    hex::decode_to_slice(value, &mut decoded).ok()?;
    Some(decoded)
}

/// An authenticated and correlated packet. Historical validity never confers fresh execution.
#[derive(Debug)]
pub struct Packet {
    value: Value,
    pin: Pin,
    decision: OffsetDateTime,
    fresh_until: OffsetDateTime,
    workers: Option<pair::Workers>,
    expectation: Option<String>,
    role_catalog: Option<role_catalog::Admitted>,
    role_review: Option<role_catalog::Admitted>,
}

impl Packet {
    /// Decodes bounded duplicate-free JSON, verifies both signatures and the grant at decision time.
    pub fn verify(bytes: &[u8], trust: &Trust, now: OffsetDateTime) -> Result<Self> {
        let value = strict_json(bytes).map_err(|_| Error::Invalid)?;
        Self::from_value(value, trust, now)
    }

    fn from_value(value: Value, trust: &Trust, now: OffsetDateTime) -> Result<Self> {
        exact_keys(&value, &["invocation", "executionBinding", "request"])?;
        let i = &value["invocation"];
        let b = &value["executionBinding"];
        let r = &value["request"];
        let profile = pair::request_profile(r)?;
        require(text(r, "text")?.len() <= 4096, Error::Grant)?;
        let workers = if profile == pair::PROFILE || profile == pair::OUTCOME_PROFILE {
            Some(pair::workers(&i["workerEnrollment"])?)
        } else {
            None
        };
        let expectation = if profile == pair::OUTCOME_PROFILE {
            Some(text(r, "expectedDigest")?.to_owned())
        } else {
            None
        };
        schema::binding(b)?;
        let auth = &i["authentication"];
        let mut matches = trust.pins.iter().filter(|p| {
            i["producerInstance"] == p.producer_instance
                && auth["keyId"] == p.key_id
                && auth["proofRef"] == p.proof_ref
        });
        let pin = matches.next().ok_or(Error::Trust)?;
        require(matches.next().is_none(), Error::Trust)?;
        let decision = time_field(&b["decisionTimestamp"])?;
        require(decision <= now, Error::Trust)?;
        pin.valid_at(decision)?;
        pin.verify(b, BINDING_DOMAIN)?;
        pin.verify(i, INVOCATION_DOMAIN)?;
        require(
            b["producer"]["component"] == "coven-daemon"
                && b["producer"]["instanceId"] == pin.producer_instance,
            Error::Trust,
        )?;
        // Admission runs only after both signatures verify. Every admission
        // refusal is a grant refusal at this boundary. Each role-catalog profile
        // admits only its own request, catalog and enrollment.
        type Admit = fn(
            &Value,
            &Value,
            &[String],
        )
            -> std::result::Result<role_catalog::Admitted, role_catalog::Refusal>;
        let admit = |admit: Admit| -> Result<role_catalog::Admitted> {
            let granted: Vec<String> = serde_json::from_value(b["capabilities"]["granted"].clone())
                .map_err(|_| Error::Grant)?;
            admit(r, &i["workerEnrollment"], &granted).map_err(|refusal| match refusal {
                role_catalog::Refusal::Invalid => Error::Invalid,
                role_catalog::Refusal::UnsupportedCatalog | role_catalog::Refusal::Denied(_) => {
                    Error::Grant
                }
            })
        };
        let role_catalog = if profile == role_catalog::PROFILE {
            Some(admit(role_catalog::admit)?)
        } else {
            None
        };
        let role_review = if profile == role_review::PLACEMENT {
            use psyche_core::contracts::role::assignment::{PLACED_SCHEMA, Placement};
            let mut admitted = admit(role_review::placed)?;
            let selections: Placement = serde_json::from_value(i["familiarSelections"].clone())
                .map_err(|_| Error::Grant)?;
            selections
                .validate(
                    &pin.producer_instance,
                    &pin.key_id,
                    &admitted.assignments.assignments,
                )
                .map_err(|_| Error::Grant)?;
            admitted.assignments.familiar_selections = Some(selections);
            admitted.assignments.schema_version = PLACED_SCHEMA.to_owned();
            Some(admitted)
        } else if profile == role_review::PROFILE {
            Some(admit(role_review::admit)?)
        } else {
            None
        };
        let mut expected = json!({"profile":profile,"audience":AUDIENCE,"producerInstance":pin.producer_instance,
            "invocationKey":b["base"]["adoptionKey"],"requestDigest":wire_digest(r)?,
            "bindingDigest":format!("sha256:{}",text(&b["integrity"],"value")?),
            "integrity":i["integrity"],"authentication":i["authentication"]});
        if let Some(workers) = &workers {
            expected["workerEnrollment"] = json!(workers);
        }
        if profile == role_review::PLACEMENT {
            expected["familiarSelections"] = i["familiarSelections"].clone();
        }
        if role_catalog.is_some() || role_review.is_some() {
            // Admission decoded every field of the enrollment; nothing unknown remains.
            expected["workerEnrollment"] = i["workerEnrollment"].clone();
        }
        for k in CORRELATION {
            expected[k] = b["base"][k].clone();
        }
        require(i == &expected, Error::Conflict)?;
        let operation = text(r, "operation")?;
        let fresh_until = validate_grant(
            b,
            decision,
            operation,
            profile,
            workers.as_ref(),
            role_catalog.as_ref().or(role_review.as_ref()),
        )?;
        if operation == "retention-report" {
            retention::report(text(r, "text")?)?;
        }
        Ok(Self {
            value,
            pin: pin.clone(),
            decision,
            fresh_until,
            workers,
            expectation,
            role_catalog,
            role_review,
        })
    }

    /// The admitted role-catalog workers. Absent for every other profile.
    pub fn role_catalog(&self) -> Option<&role_catalog::Admitted> {
        self.role_catalog.as_ref()
    }

    /// Whether this authority may reserve a previously unseen attempt now.
    pub fn fresh(&self, now: OffsetDateTime) -> bool {
        now >= self.decision && now < self.fresh_until && self.pin.valid_at(now).is_ok()
    }
    /// Stable producer namespace, key and attempt.
    pub fn identity(&self) -> Result<(&str, &str, &str)> {
        let i = &self.value["invocation"];
        Ok((
            &self.pin.producer_instance,
            text(i, "invocationKey")?,
            text(i, "attemptId")?,
        ))
    }
    /// Digest of the complete request covered by the verified producer invocation.
    pub fn request_digest(&self) -> Result<&str> {
        text(&self.value["invocation"], "requestDigest")
    }
    /// Complete immutable evidence for durable association comparisons.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        canonical(&self.value)
    }
    /// Complete independent trust snapshot at admission.
    pub fn pin_bytes(&self) -> Result<Vec<u8>> {
        canonical(&self.pin)
    }
    /// Digest identifying the owner's exact public trust snapshot used on this read.
    pub fn pin_digest(&self) -> Result<String> {
        Ok(format!("sha256:{}", hex_digest(&self.pin_bytes()?)))
    }
    /// Check the original owner provisioned the same identity and key; current validity and revocation
    /// are independently enforced by verification. Later nonrevoking rotation may shorten validUntil.
    pub fn check_original_pin(&self, bytes: &[u8]) -> Result<()> {
        let old: Pin = serde_json::from_slice(bytes).map_err(|_| Error::Trust)?;
        require(
            old.producer_instance == self.pin.producer_instance
                && old.role == self.pin.role
                && old.key_id == self.pin.key_id
                && old.proof_ref == self.pin.proof_ref
                && old.public_key_der_hex == self.pin.public_key_der_hex,
            Error::Trust,
        )?;
        old.valid_at(self.decision)
    }
    /// Exact UTF-8 bytes the host is authorized to hash.
    pub fn input(&self) -> Result<&[u8]> {
        Ok(text(&self.value["request"], "text")?.as_bytes())
    }
    /// Binds a host-observed digest to this particular invocation and execution.
    pub fn result(&self, execution_id: &str, output_digest: &str) -> Value {
        let i = &self.value["invocation"];
        json!({"profile":"psyche.automation.result.v1","producerInstance":i["producerInstance"],"invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],"executionId":execution_id,"outputDigest":output_digest})
    }
    /// Whether this packet names the opt-in retention operation.
    pub fn is_retention_report(&self) -> bool {
        self.value["request"]["operation"] == "retention-report"
    }
    /// Computes the result of the exact operation covered by the signed descriptor.
    pub fn observed_result(&self, id: &str) -> Result<Value> {
        if self.is_retention_report() {
            let report = retention::report(text(&self.value["request"], "text")?)?;
            let mut result = self.result(id, &format!("sha256:{}", hex_digest(report.as_bytes())));
            result["report"] = Value::String(report);
            Ok(result)
        } else {
            Ok(self.result(id, &format!("sha256:{}", hex_digest(self.input()?))))
        }
    }
    /// Checks a stored result against full correlation and the deterministic public-byte operation.
    pub fn check_result(&self, id: &str, result: &Value) -> Result<()> {
        if self.role_review().is_some() {
            return self.check_review_result(id, result);
        }
        if self.workers().is_some() || self.role_catalog().is_some() {
            return self.check_pair_result(id, result);
        }
        require(result == &self.observed_result(id)?, Error::Conflict)
    }
}

fn validate_grant(
    b: &Value,
    decision: OffsetDateTime,
    operation: &str,
    profile: &str,
    workers: Option<&pair::Workers>,
    role_catalog: Option<&role_catalog::Admitted>,
) -> Result<OffsetDateTime> {
    let a = &b["authorization"];
    let f = &b["familiar"];
    let caps = json!(["analysis.read"]);
    let requested = json!({"requested":caps,"granted":caps,"denied":[],"degraded":[]});
    let (version, descriptor) = match (workers, operation) {
        (Some(workers), "sha256-then-verify") if profile == pair::OUTCOME_PROFILE => (
            pair::OUTCOME_DESCRIPTOR_VERSION,
            workers.descriptor_for(pair::OUTCOME_PROFILE),
        ),
        (Some(workers), "sha256-then-verify") => (pair::DESCRIPTOR_VERSION, workers.descriptor()),
        (None, "sha256-then-verify") if profile == role_catalog::PROFILE => (
            role_catalog::DESCRIPTOR_VERSION,
            role_catalog.ok_or(Error::Grant)?.descriptor.clone(),
        ),
        (None, "propose-then-review") if profile == role_review::PLACEMENT => (
            "role-catalog.3",
            role_catalog.ok_or(Error::Grant)?.descriptor.clone(),
        ),
        (None, "propose-then-review") if profile == role_review::PROFILE => (
            role_review::DESCRIPTOR_VERSION,
            role_catalog.ok_or(Error::Grant)?.descriptor.clone(),
        ),
        (None, "sha256" | "retention-report") => {
            let version = if operation == "sha256" {
                "sha256-text.1"
            } else {
                "retention-report.1"
            };
            let mut descriptor = json!({"profile":PROFILE,"runtime":"psyche","operation":operation,"maxTextBytes":4096,"capabilities":caps});
            if operation == "retention-report" {
                descriptor["inputPath"] = json!("retention.txt");
            }
            (version, descriptor)
        }
        _ => return Err(Error::Grant),
    };
    let runtime = json!({"runtimeId":"psyche","descriptorVersion":version,"descriptorDigest":digest_value(&hex_digest(&canonical(&descriptor)?)),"capabilities":caps,"selectionRationale":"exact_requirement_match"});
    let authorized_dispatch = match a["operation"].as_str() {
        Some("automation.dispatch.scheduled") => true,
        Some("automation.dispatch.mission") if operation == "retention-report" => {
            let mission = text(&b["base"], "automationId")?;
            let suffix = mission.strip_prefix("mission-").unwrap_or("");
            suffix.len() == 32
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                && b["base"]["occurrenceId"] == format!("occ-{mission}")
                && b["base"]["adoptionKey"] == format!("psyche:{mission}")
        }
        _ => false,
    };
    require(
        b["capabilities"] == requested
            && b["runtime"] == runtime
            && b["risk"] == json!({"riskClass":"R0","sideEffectClass":"local_read"})
            && b["approval"]["requirement"] == "not_required"
            && a["outcome"] == "permit"
            && authorized_dispatch
            && a["replayState"] == "fresh"
            && b["principal"]["authenticationState"] == "authenticated"
            && a["decisionId"] == b["threads"]["decisionId"]
            && a["decisionDigest"] == b["threads"]["decisionDigest"]
            && f["statusAtDecision"] == "active"
            && f["revocation"]["state"] == "not_revoked"
            && f["retirement"]["state"] == "not_retired",
        Error::Grant,
    )?;
    let start = time_field(&a["validFrom"])?;
    let end = time_field(&a["validUntil"])?;
    let familiar_end = time_field(&f["validTime"]["notAfter"])?;
    let verified = time_field(&f["verifiedAt"])?;
    let freshness = f["freshnessBoundSeconds"]
        .as_i64()
        .filter(|v| (1..=300).contains(v))
        .ok_or(Error::Grant)?;
    require(
        time_field(&a["issuedAt"])? <= start
            && start <= decision
            && decision < end
            && time_field(&f["validTime"]["notBefore"])? <= decision
            && decision < familiar_end
            && verified <= decision
            && decision - verified <= Duration::seconds(freshness)
            && time_field(&f["revocation"]["checkedAt"])? <= decision
            && time_field(&f["retirement"]["checkedAt"])? <= decision,
        Error::Grant,
    )?;
    Ok(end
        .min(familiar_end)
        .min(verified + Duration::seconds(freshness)))
}
