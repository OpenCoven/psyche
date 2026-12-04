//! Single-use interactive authority for one fresh local host entry.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};
use std::time::{Duration as Elapsed, Instant};

/// Capability negotiated before the producer commits a fresh reservation.
pub const LIVE_PROFILE: &str = "coven.psyche.host-admission.v1";
const DOMAIN: &str = "opencoven:coven-psyche-host-admission:v1";
const TTL: Duration = Duration::seconds(10);

/// A challenge generated independently for one live consumer process and one response.
#[derive(Debug)]
pub struct Challenge {
    nonce: String,
    started: Instant,
}
impl Challenge {
    /// Obtain 256 unpredictable bits from the operating system.
    pub fn new() -> Result<Self> {
        let mut bytes = [0; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| Error::Trust)?;
        Ok(Self {
            nonce: hex::encode(bytes),
            started: Instant::now(),
        })
    }
    /// Public random challenge carried on the authenticated local exchange.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }
    /// Accept exactly one fresh response for this process and original signed request.
    pub fn answer(self, packet: &Packet, raw: &[u8], now: OffsetDateTime) -> Result<Permit> {
        require(
            self.started.elapsed() < Elapsed::from_secs(10),
            Error::Expired,
        )?;
        let permit = Permit::verify(packet, raw, now)?;
        require(permit.nonce == self.nonce, Error::Conflict)?;
        Ok(permit)
    }
}

/// Authenticated producer proof. Evidence replay alone cannot construct a fresh challenge response.
#[derive(Debug)]
pub struct Permit {
    nonce: String,
    issued: OffsetDateTime,
    bytes: Vec<u8>,
}
impl Permit {
    /// Validates the exact producer key, nonce shape, correlation and signing window at the supplied instant.
    pub fn verify(packet: &Packet, raw: &[u8], at: OffsetDateTime) -> Result<Self> {
        require(raw.len() <= 8192, Error::Invalid)?;
        let v = strict_json(raw).map_err(|_| Error::Invalid)?;
        let i = &packet.value["invocation"];
        let nonce = text(&v, "nonce")?;
        require(lower_hex::<32>(nonce).is_some(), Error::Invalid)?;
        let stamp = text(&v, "issuedAt")?;
        require(
            stamp.len() == 24 && stamp.as_bytes()[19] == b'.' && stamp.ends_with('Z'),
            Error::Invalid,
        )?;
        let issued = time_field(&v["issuedAt"])?;
        require(
            packet.decision <= issued && packet.fresh(issued),
            Error::Expired,
        )?;
        let expected = json!({"profile":LIVE_PROFILE,"audience":AUDIENCE,"producerInstance":i["producerInstance"],
            "invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],
            "bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",text(&i["integrity"],"value")?),
            "nonce":nonce,"issuedAt":v["issuedAt"],"integrity":v["integrity"],"authentication":v["authentication"]});
        require(v == expected, Error::Conflict)?;
        packet.pin.verify(&v, DOMAIN)?;
        let permit = Self {
            nonce: nonce.to_owned(),
            issued,
            bytes: canonical(&v)?,
        };
        require(permit.fresh(packet, at), Error::Expired)?;
        Ok(permit)
    }
    /// Freshness for the reservation transaction and separate host entry transaction.
    pub fn fresh(&self, packet: &Packet, at: OffsetDateTime) -> bool {
        at >= self.issued && at - self.issued < TTL && packet.fresh(at)
    }
    /// Original complete signed permit for offline audit of the committed reservation.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
