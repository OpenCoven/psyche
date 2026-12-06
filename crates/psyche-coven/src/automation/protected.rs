//! The separately negotiated, signed fixture-marker profile for one protected step.
use super::*;

/// Versioned producer profile for the bounded fixture operation.
pub const PROFILE: &str = "coven.psyche.protected-step.v1";
/// Version admitting independently signed closure or issuance reservations.
pub const PROFILE_V2: &str = "coven.psyche.protected-step.v2";
/// Signed terminal no-effect outcome profile.
pub const CLOSE_PROFILE: &str = "coven.psyche.protected-close.v1";
/// Signed pre-issuance reservation profile.
pub const ISSUANCE_PROFILE: &str = "coven.psyche.protected-issuance.v1";
const DOMAIN_V2: &str = "opencoven:coven-psyche-protected-step:v2";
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
    /// The pending request positively enrolled in the recoverable close profile.
    pub close_enabled: bool,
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
            (v["profile"] == PROFILE || v["profile"] == PROFILE_V2)
                && v["operation"] == "record-fixture-marker",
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
        let close_enabled = v["profile"] == PROFILE_V2;
        pin.verify(&v, if close_enabled { DOMAIN_V2 } else { DOMAIN })?;
        Ok(Self {
            close_enabled,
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

/// Verified immutable closure or issuance reservation, tied to the full signed pending request.
#[derive(Debug)]
pub struct Fence {
    /// Complete canonical signed body.
    pub packet: Vec<u8>,
    /// Timestamp under the producer signature.
    pub at: OffsetDateTime,
    /// Closure disposition. An issuance reservation has no closure outcome.
    pub outcome: Option<String>,
}

impl Fence {
    /// Verify the signature and all fields against the retained pending packet.
    pub fn verify(raw: &[u8], pending: &Step, close: bool, now: OffsetDateTime) -> Result<Self> {
        let value = strict_json(raw).map_err(|_| Error::Invalid)?;
        let mut keys = vec![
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
            "pendingDigest",
            "integrity",
            "authentication",
        ];
        let (profile, domain, stamp) = if close {
            keys.push("outcome");
            (
                CLOSE_PROFILE,
                "opencoven:coven-psyche-protected-close:v1",
                "closedAt",
            )
        } else {
            (
                ISSUANCE_PROFILE,
                "opencoven:coven-psyche-protected-issuance:v1",
                "reservedAt",
            )
        };
        keys.push(stamp);
        exact_keys(&value, &keys)?;
        let correlation: Correlation =
            serde_json::from_value(value.clone()).map_err(|_| Error::Invalid)?;
        require(
            pending.close_enabled
                && pending.decision_ref.is_none()
                && value["profile"] == profile
                && correlation == pending.correlation
                && value["pendingDigest"] == format!("sha256:{}", hex_digest(&pending.packet)),
            Error::Conflict,
        )?;
        let at = time_field(&value[stamp])?;
        require(pending.issued <= at && at <= now, Error::Expired)?;
        pending.pin.valid_at(at)?;
        pending.pin.verify(&value, domain)?;
        let outcome = if close {
            let outcome = text(&value, "outcome")?;
            require(matches!(outcome, "expired" | "withdrawn"), Error::Invalid)?;
            require(
                outcome != "expired" || at >= pending.expires,
                Error::Expired,
            )?;
            Some(outcome.to_owned())
        } else {
            require(at < pending.expires, Error::Expired)?;
            None
        };
        Ok(Self {
            packet: canonical(&value)?,
            at,
            outcome,
        })
    }
}
