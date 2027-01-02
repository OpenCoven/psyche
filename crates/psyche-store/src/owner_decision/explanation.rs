//! Local proof references for a verified historical read. No signer callback,
//! raw packet, credential, worker output or additional authority is exposed.
use super::{
    Denial, Evidence, Fact, Hash, Pins, RecordId, Recovery, Result, domain, hash, needs_current,
    read_history,
};
use serde::Serialize;
use std::path::Path;

pub const PROFILE: &str = "psyche.experimental.owner-history.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Request,
    Answer,
    Acknowledgement,
    Consumption,
    Revocation,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    pub stage: Stage,
    /// Database order within this adjunct only. Never a durable identifier.
    pub sequence: i64,
    pub signed_at: i64,
    /// Local sample before writing. Not a receipt or a commit timestamp.
    pub sampled_at: i64,
    pub packet: Hash,
    pub evidence: Hash,
    /// True only for a verified two-party challenge in this retained event.
    pub eligibility_checked_at_admission: bool,
}

impl Event {
    pub(super) fn verified(sequence: i64, evidence: &Evidence, raw: &[u8]) -> Result<Self> {
        let p = &evidence.packet;
        let stage = match p.fact {
            Fact::Request { .. } => Stage::Request,
            Fact::Answer { .. } => Stage::Answer,
            Fact::Acknowledge { .. } => Stage::Acknowledgement,
            Fact::Consume { .. } => Stage::Consumption,
            Fact::Revoke { .. } => Stage::Revocation,
        };
        Ok(Self {
            stage,
            sequence,
            signed_at: p.at,
            sampled_at: evidence.committed,
            packet: hash(p)?,
            evidence: Hash::from_raw_bytes(raw),
            eligibility_checked_at_admission: needs_current(&p.fact),
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Explanation {
    pub profile: &'static str,
    pub verification_domain: Hash,
    pub decision: Recovery,
    pub events: Vec<Event>,
}

/// Revalidates the original decision and at most five events in one snapshot.
/// Missing events establish no conclusion about another host or restored copy.
pub fn inspect(path: &Path, id: &RecordId, pins: &Pins) -> Result<Explanation> {
    let history = read_history(path, id, pins)?;
    Ok(Explanation {
        profile: PROFILE,
        verification_domain: domain(pins)?,
        decision: history.view.ok_or(Denial::Missing)?,
        events: history.events,
    })
}
