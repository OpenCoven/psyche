//! Coven base receipt and signed terminal authority sidecar.
use super::*;
use psyche_core::digest::{Sha256Digest, digest};

/// Validated terminal packet still requiring a match with the original local host result.
#[derive(Debug)]
pub struct Terminal {
    /// Authenticated original invocation.
    pub packet: Packet,
    value: Value,
}
impl Terminal {
    /// Authenticates the original invocation, terminal sidecar, base receipt and result commitments.
    pub fn verify(bytes: &[u8], trust: &Trust, now: OffsetDateTime) -> Result<Self> {
        let value = strict_json(bytes).map_err(|_| Error::Invalid)?;
        let mut original = value.clone();
        let extension = original
            .as_object_mut()
            .ok_or(Error::Invalid)?
            .remove("protectedClosure");
        exact_keys(
            &original,
            &["packet", "result", "baseReceipt", "receiptEvidence"],
        )?;
        let packet = Packet::from_value(value["packet"].clone(), trust, now)?;
        let receipt = &value["baseReceipt"];
        let e = &value["receiptEvidence"];
        let result = &value["result"];
        let b = &packet.value["executionBinding"];
        schema::receipt(receipt, e)?;
        packet.pin.verify(e, RECEIPT_DOMAIN)?;
        let produced = time_field(&receipt["producedAt"])?;
        packet.pin.valid_at(produced)?;
        if let Some(ext) = extension {
            exact_keys(
                &ext,
                &[
                    "profile",
                    "producerInstance",
                    "receiptId",
                    "receiptDigest",
                    "closureDigest",
                    "integrity",
                    "authentication",
                ],
            )?;
            require(
                packet.workers().is_some()
                    && packet.expected_digest().is_none()
                    && ext["profile"] == "coven.psyche.protected-close-receipt.v1"
                    && ext["producerInstance"] == packet.pin.producer_instance
                    && ext["receiptId"] == receipt["receiptId"]
                    && ext["receiptDigest"]
                        == format!("sha256:{}", hex_digest(&canonical(&original)?))
                    && text(&ext, "closureDigest")?
                        .strip_prefix("sha256:")
                        .and_then(lower_hex::<32>)
                        .is_some(),
                Error::Conflict,
            )?;
            packet
                .pin
                .verify(&ext, "opencoven:coven-psyche-protected-close-receipt:v1")?;
        }
        require(packet.decision <= produced && produced <= now, Error::Trust)?;
        let mut body = receipt.clone();
        body.as_object_mut()
            .ok_or(Error::Invalid)?
            .remove("integrity");
        let computed = digest_value(&hex_digest(&canonical(&body)?));
        let mut integrity = computed.clone();
        integrity["authentication"] = json!("none");
        require(
            e["baseReceiptDigest"] == computed
                && receipt["integrity"] == integrity
                && receipt["resultDigest"] == digest_value(&hex_digest(&canonical(result)?))
                && packet.accepts_receipt_outcome(&receipt["outcome"])?
                && receipt["producer"] == b["producer"]
                && receipt["sideEffectClass"] == b["risk"]["sideEffectClass"]
                && receipt["runtime"]["runtimeId"] == b["runtime"]["runtimeId"]
                && receipt["runtime"]["capabilities"] == b["runtime"]["capabilities"]
                && receipt["authority"]["principal"]["principalId"]
                    == b["principal"]["principalId"]
                && receipt["exercisedCapabilities"] == b["capabilities"]["granted"],
            Error::Conflict,
        )?;
        require(
            e["bindingId"] == b["bindingId"]
                && e["bindingDigest"] == b["integrity"]
                && e["receiptId"] == receipt["receiptId"]
                && e["principalId"] == b["principal"]["principalId"]
                && e["capabilities"]["exercised"] == receipt["exercisedCapabilities"],
            Error::Conflict,
        )?;
        for k in CORRELATION {
            require(e[k] == b["base"][k] && receipt[k] == e[k], Error::Conflict)?;
        }
        for k in [
            "approval",
            "risk",
            "decisionTimestamp",
            "producer",
            "privacy",
        ] {
            require(e[k] == b[k], Error::Conflict)?;
        }
        // The published sidecar schema fixes exactly which fields each projection contains.
        for section in ["familiar", "authorization", "runtime", "capabilities"] {
            for (key, v) in e[section].as_object().ok_or(Error::Invalid)? {
                if section != "capabilities" || key != "exercised" {
                    require(Some(v) == b[section].get(key), Error::Conflict)?;
                }
            }
        }
        packet.check_result(text(result, "executionId")?, result)?;
        Ok(Self { packet, value })
    }
    /// Signed closure commitment on the aggregate terminal, if present.
    pub fn closure_digest(&self) -> Option<&str> {
        self.value
            .get("protectedClosure")?
            .get("closureDigest")?
            .as_str()
    }

    /// Checks a verified terminal claim against the actual persisted host result.
    pub fn check_host(&self, result: &Value) -> Result<()> {
        require(self.value["result"] == *result, Error::Conflict)
    }
    /// Require that this terminal receipt was produced after the local live admission.
    pub fn after_admission(&self, at: OffsetDateTime) -> Result<()> {
        require(
            time_field(&self.value["baseReceipt"]["producedAt"])? >= at,
            Error::Conflict,
        )
    }
    /// Execution named by the authenticated result.
    pub fn execution_id(&self) -> Result<&str> {
        text(&self.value["result"], "executionId")
    }

    /// Conservative signed bounds on worker observation, from decision to settlement.
    pub fn observation_interval(&self) -> Result<(OffsetDateTime, OffsetDateTime)> {
        Ok((
            self.packet.decision,
            time_field(&self.value["baseReceipt"]["producedAt"])?,
        ))
    }

    /// Owner comparison keys covering the principal with audience and the full familiar binding.
    pub fn subject(&self) -> Result<(Sha256Digest, Sha256Digest)> {
        let binding = &self.value["packet"]["executionBinding"];
        Ok((
            digest(&(AUDIENCE, &binding["principal"])).map_err(|_| Error::Invalid)?,
            digest(&binding["familiar"]).map_err(|_| Error::Invalid)?,
        ))
    }

    /// Immutable receipt identifier for operator readback.
    pub fn receipt_id(&self) -> Result<&str> {
        text(&self.value["baseReceipt"], "receiptId")
    }
    /// Canonical complete evidence for offline recovery.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        canonical(&self.value)
    }
}
