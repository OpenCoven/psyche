//! The separately negotiated, signed fixture-marker profile for one protected step.
use super::*;

/// Versioned producer profile for the bounded fixture operation.
pub const PROFILE: &str = "coven.psyche.protected-step.v1";
const DOMAIN: &str = "opencoven:coven-psyche-protected-step:v1";

/// Immutable names and commitments shared by the pending request and its exact approval.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Correlation {
    /// Producer trust namespace.
    pub producer_instance: String,
    /// Original pair idempotency key.
    pub invocation_id: String,
    /// Original attempt.
    pub attempt_id: String,
    /// Retained pair execution identity.
    pub graph_id: String,
    /// Verifier assignment digest.
    pub lane_id: String,
    /// Additional protected step.
    pub step_id: String,
    /// Bounded fixture operation.
    pub operation: String,
    /// Authorized scope commitment.
    pub scope_digest: String,
    /// Authorized request commitment.
    pub request_digest: String,
    /// Immutable owner request reference.
    pub approval_ref: String,
}

/// A bounded, verified producer attestation. Current authorization is checked again under lock.
#[derive(Debug)]
pub struct Step {
    /// Original operation and owner request.
    pub correlation: Correlation,
    /// Immutable decision when approval is present.
    pub decision_ref: Option<String>,
    /// Canonical authenticated packet.
    pub packet: Vec<u8>,
    /// Canonical current verification pin.
    pub original_pin: Vec<u8>,
    pin: Pin,
    /// Decision timestamp.
    pub issued: OffsetDateTime,
    /// Fresh admission deadline.
    pub expires: OffsetDateTime,
}

impl Step {
    /// Verify the exact phase, domain signature, pin and bounded immutable commitments.
    pub fn verify(bytes: &[u8], trust: &Trust, now: OffsetDateTime) -> Result<Self> {
        let v = strict_json(bytes).map_err(|_| Error::Invalid)?;
        exact_keys(
            &v,
            &[
                "profile",
                "producerInstance",
                "invocationId",
                "attemptId",
                "graphId",
                "laneId",
                "stepId",
                "operation",
                "scopeDigest",
                "requestDigest",
                "approvalRef",
                "decisionRef",
                "phase",
                "issuedAt",
                "expiresAt",
                "integrity",
                "authentication",
            ],
        )?;
        require(
            v["profile"] == PROFILE && v["operation"] == "record-fixture-marker",
            Error::Grant,
        )?;
        for field in [
            "producerInstance",
            "invocationId",
            "attemptId",
            "graphId",
            "laneId",
            "stepId",
            "approvalRef",
        ] {
            require(valid_ref(text(&v, field)?), Error::Invalid)?;
        }
        for field in ["scopeDigest", "requestDigest"] {
            require(lower_hex::<32>(text(&v, field)?).is_some(), Error::Invalid)?;
        }
        let decision_ref = match (text(&v, "phase")?, &v["decisionRef"]) {
            ("pending", Value::Null) => None,
            ("approved", Value::String(r)) if valid_ref(r) => Some(r.clone()),
            _ => return Err(Error::Invalid),
        };
        let issued = time_field(&v["issuedAt"])?;
        let expires = time_field(&v["expiresAt"])?;
        require(
            issued <= now && issued < expires && expires - issued <= Duration::days(1),
            Error::Expired,
        )?;
        let mut pins = trust.pins.iter().filter(|p| {
            v["producerInstance"] == p.producer_instance
                && v["authentication"]["keyId"] == p.key_id
                && v["authentication"]["proofRef"] == p.proof_ref
        });
        let pin = pins.next().ok_or(Error::Trust)?;
        require(pins.next().is_none(), Error::Trust)?;
        pin.valid_at(issued)?;
        pin.verify(&v, DOMAIN)?;
        Ok(Self {
            correlation: serde_json::from_value(v.clone()).map_err(|_| Error::Invalid)?,
            decision_ref,
            packet: canonical(&v)?,
            original_pin: canonical(pin)?,
            pin: pin.clone(),
            issued,
            expires,
        })
    }

    /// Whether the owner pin and attestation remain valid for a new mutation now.
    pub fn fresh(&self, now: OffsetDateTime) -> bool {
        self.issued <= now && now < self.expires && self.pin.valid_at(now).is_ok()
    }
}

fn valid_ref(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && value.bytes().all(|b| b.is_ascii_graphic())
}
