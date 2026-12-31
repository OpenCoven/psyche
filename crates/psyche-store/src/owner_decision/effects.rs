//! Offline evidence adapter over the original Psyche reservation, effect host
//! and terminal stores. No dispatch, retry, cancellation or settlement operation.
use super::{Denial, Hash, Pins, Recovery, Result, Signature, VerifyingKey, bytes, hash, recover};
use crate::automation::{self, Association};
use psyche_core::id::RecordId;
use serde::{Deserialize, Serialize};
use std::path::Path;

const PROFILE: &str = "psyche.experimental.owner-effect.v1";

/// Minimal claims retained by a disposable host. The host signs its result
/// independently. A separate producer signature is required for settlement.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub evidence: Hash,
    pub signature: Vec<u8>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Observation {
    pub decision: Recovery,
    pub reservation: Option<Hash>,
    pub application: Option<Hash>,
    pub verified_receipt: Option<Hash>,
    pub terminal_settlement: Option<Hash>,
}

fn validate(key: &VerifyingKey, raw: &[u8], msg: &[u8]) -> Result<()> {
    let sig = Signature::from_slice(raw).map_err(|_| Denial::Unauthenticated)?;
    key.verify_strict(msg, &sig)
        .map_err(|_| Denial::Unauthenticated)
}

fn proof(raw: &[u8], key: &VerifyingKey, stage: &str, prior: &Hash) -> Result<Hash> {
    if raw.len() > 1024 {
        return Err(Denial::Malformed);
    }
    let p: Proof = serde_json::from_slice(raw).map_err(|_| Denial::Malformed)?;
    if bytes(&p)? != raw {
        return Err(Denial::Malformed);
    }
    validate(
        key,
        &p.signature,
        &bytes(&(PROFILE, stage, prior, &p.evidence))?,
    )?;
    Ok(p.evidence)
}

fn observation_error(error: automation::Error) -> Denial {
    match error {
        automation::Error::Storage => Denial::Unavailable,
        automation::Error::Conflict | automation::Error::Consumed => Denial::Conflict,
        automation::Error::Expired => Denial::Stale,
    }
}

/// Revalidate every retained producer and host link. A missing host result
/// after entry, or even a missing reservation after restore, cannot prove
/// that an operation did not survive its original process.
pub fn inspect(
    db: &Path,
    dir: &Path,
    id: &RecordId,
    pins: &Pins,
    host: &VerifyingKey,
) -> Result<Observation> {
    if host.is_weak()
        || [
            pins.identity,
            pins.threads,
            pins.coven,
            pins.measurement,
            pins.reviewer,
        ]
        .contains(host)
    {
        return Err(Denial::Unauthenticated);
    }
    let decision = recover(db, id, pins)?;
    let mut view = Observation {
        decision,
        reservation: None,
        application: None,
        verified_receipt: None,
        terminal_settlement: None,
    };
    let v = &view.decision;
    let Some((consumed, committed)) = &v.consumption_proof else {
        return Ok(view);
    };
    let q = &v.proposal;
    let packet = bytes(&(PROFILE, &v.request, consumed, &q.execution, &q.action))?;
    let binding = Association {
        producer: &q.producer,
        invocation: v.approval.as_str(),
        attempt: q.attempt.as_str(),
        packet: &packet,
        pin: host.as_bytes(),
    };
    let Some(res) = automation::lookup(dir, &binding).map_err(observation_error)? else {
        return Ok(view);
    };
    if res.original_pin != host.as_bytes()
        || res.continuation.is_some()
        || res.admitted_ms / 1000 < *committed
        || res.admitted_ms / 1000 >= q.expires
    {
        return Err(Denial::WrongContext);
    }
    validate(
        &pins.coven,
        &res.permit,
        &bytes(&(
            PROFILE,
            "reserve",
            Hash::from_raw_bytes(&packet),
            host.to_bytes(),
        ))?,
    )?;
    let reservation = hash(&(
        PROFILE,
        &res.execution,
        res.admitted_ms,
        Hash::from_raw_bytes(&packet),
        Hash::from_raw_bytes(&res.permit),
    ))?;
    view.reservation = Some(reservation.clone());
    let result =
        automation::host_result(dir, &res.execution, &binding).map_err(observation_error)?;
    let Some(raw) = result else {
        if res.receipt.is_some() {
            return Err(Denial::Corrupt);
        }
        return Ok(view);
    };
    view.application = Some(proof(&raw, host, "applied", &reservation)?);
    let receipt = Hash::from_raw_bytes(&raw);
    view.verified_receipt = Some(receipt.clone());
    if let Some(terminal) = res.receipt {
        view.terminal_settlement = Some(proof(&terminal, &pins.coven, "settled", &receipt)?);
    }
    Ok(view)
}
