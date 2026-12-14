//! Single-use interactive authority for one fresh local host entry.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};
use std::time::{Duration as Elapsed, Instant};

/// Capability negotiated before the producer commits a fresh reservation.
pub const LIVE_PROFILE: &str = "coven.psyche.host-admission.v1";
const DOMAIN: &str = "opencoven:coven-psyche-host-admission:v1";
/// Capability of a host that asks the producer to admit each worker assignment (#99).
pub const WORKER_PROFILE: &str = "coven.psyche.worker-admission.v1";
const WORKER_DOMAIN: &str = "opencoven:coven-psyche-worker-admission:v1";
/// Profile of the producer's signed stop of one running, admitted worker (#99 row 15).
pub const STOP_PROFILE: &str = "coven.psyche.worker-stop.v1";
const STOP_DOMAIN: &str = "opencoven:coven-psyche-worker-stop:v1";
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
    /// The frame that asks the producer to admit the reservation.
    pub fn frame(&self) -> Value {
        json!({"status": "admission_challenge", "nonce": self.nonce})
    }
    /// The frame that asks the producer to admit one worker assignment.
    pub fn worker_frame(&self, assignment: &Assignment<'_>) -> Value {
        json!({
            "status": "worker_admission_challenge",
            "nonce": self.nonce,
            "executionId": assignment.execution,
            "role": assignment.role,
            "assignmentDigest": assignment.digest,
            "dependency": assignment.dependency
        })
    }
    /// Accept exactly one fresh admission of this assignment, for this process and challenge.
    pub fn answer_worker(
        self,
        packet: &Packet,
        raw: &[u8],
        assignment: &Assignment<'_>,
        now: OffsetDateTime,
    ) -> Result<WorkerPermit> {
        require(
            self.started.elapsed() < Elapsed::from_secs(10),
            Error::Expired,
        )?;
        WorkerPermit::verify(packet, raw, &self.nonce, assignment, now)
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

/// One worker assignment under an admitted reservation. Its digest already commits the
/// profile, execution, original attempt, the worker's role, enrollment and grant, and the
/// retained outcome it depends on.
#[derive(Debug, Clone, Copy)]
pub struct Assignment<'a> {
    /// The reserved execution the worker runs under.
    pub execution: &'a str,
    /// The role key the worker is assigned, as its profile names it.
    pub role: &'a str,
    /// The assignment digest the worker receives as its correlation.
    pub digest: &'a str,
    /// Digest of the retained outcome this assignment consumes. The first lane has none.
    pub dependency: Option<&'a str>,
}

/// The producer's admission of exactly one worker assignment. A reservation permit admits
/// no worker, and one worker's permit admits no other.
#[derive(Debug)]
pub struct WorkerPermit {
    issued: OffsetDateTime,
}
impl WorkerPermit {
    fn verify(
        packet: &Packet,
        raw: &[u8],
        nonce: &str,
        assignment: &Assignment<'_>,
        at: OffsetDateTime,
    ) -> Result<Self> {
        require(raw.len() <= 8192, Error::Invalid)?;
        let v = strict_json(raw).map_err(|_| Error::Invalid)?;
        let i = &packet.value["invocation"];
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
        let expected = json!({"profile":WORKER_PROFILE,"audience":AUDIENCE,"producerInstance":i["producerInstance"],
            "invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],
            "bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",text(&i["integrity"],"value")?),
            "executionId":assignment.execution,"role":assignment.role,"assignmentDigest":assignment.digest,
            "dependency":assignment.dependency,
            "nonce":nonce,"issuedAt":v["issuedAt"],"integrity":v["integrity"],"authentication":v["authentication"]});
        require(v == expected, Error::Conflict)?;
        packet.pin.verify(&v, WORKER_DOMAIN)?;
        let permit = Self { issued };
        require(permit.fresh(packet, at), Error::Expired)?;
        Ok(permit)
    }
    /// Freshness for this worker's claim and its separate entry.
    pub fn fresh(&self, packet: &Packet, at: OffsetDateTime) -> bool {
        at >= self.issued && at - self.issued < TTL && packet.fresh(at)
    }
}

/// The producer's signed stop of exactly one admitted, running worker. It names the worker's
/// execution, role and assignment and the nonce of that worker's own admission challenge, in its
/// own signature domain, so neither an admission permit nor a stop for another entry verifies.
#[derive(Debug)]
pub struct WorkerStop {
    bytes: Vec<u8>,
}
impl WorkerStop {
    /// Verifies one stop line against the running worker's assignment and admission nonce.
    pub fn verify(
        packet: &Packet,
        raw: &[u8],
        nonce: &str,
        assignment: &Assignment<'_>,
        at: OffsetDateTime,
    ) -> Result<Self> {
        require(raw.len() <= 8192, Error::Invalid)?;
        let v = strict_json(raw).map_err(|_| Error::Invalid)?;
        let i = &packet.value["invocation"];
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
        let expected = json!({"profile":STOP_PROFILE,"audience":AUDIENCE,"producerInstance":i["producerInstance"],
            "invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],
            "bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",text(&i["integrity"],"value")?),
            "executionId":assignment.execution,"role":assignment.role,"assignmentDigest":assignment.digest,
            "nonce":nonce,"issuedAt":v["issuedAt"],"integrity":v["integrity"],"authentication":v["authentication"]});
        require(v == expected, Error::Conflict)?;
        packet.pin.verify(&v, STOP_DOMAIN)?;
        require(
            at >= issued && at - issued < TTL && packet.fresh(at),
            Error::Expired,
        )?;
        Ok(Self {
            bytes: canonical(&v)?,
        })
    }
    /// The complete verified stop, canonicalized for the host's termination observation.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
