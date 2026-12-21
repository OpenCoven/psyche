//! Inspect sealed observations without constructing a current authority snapshot.
use super::{check_pair, history};
use crate::finite::{Unavailable, readback};
use psyche_config::Config;
use psyche_core::{contracts::strict_json, digest::Sha256Digest};
use serde_json::{Value, json};

const PROFILE: &str = "psyche.rehearsal-readback.v1";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    execution: String,
    fingerprint: Sha256Digest,
}

fn describe(evidence: &history::Evidence) -> Value {
    let attempt = evidence.attempt();
    let interruption = &evidence.observation().interruption;
    let scope = &attempt.registration.scope;
    let limits = attempt.conditions;
    let measured = &attempt.measurement;
    json!({
        "fingerprint": attempt.retained,
        "implementation": attempt.implementation,
        "terminal": attempt.registration.terminal,
        "artifact": scope.artifact,
        "matches_expected": scope.artifact == scope.expected,
        "reported": {
            "elapsed_ms": measured.elapsed_ms,
            "peak_bytes": measured.peak_bytes,
            "time_exceeded": measured.elapsed_ms > limits.elapsed_limit_ms,
            "memory_exceeded": measured.peak_bytes > limits.memory_limit_bytes,
            "trace": interruption.trace,
            "partial": interruption.partial,
            "interrupted": measured.interrupted,
            "original_preserved": measured.interrupted == limits.original,
            "recovered": measured.recovered,
            "reproduced_artifact": measured.recovered == scope.artifact,
            "recovery_receipt": measured.recovery_receipt
        }
    })
}

/// Reopen two independently pinned records in request order. The checker
/// authenticates the digest comparison. Host observations remain reports.
/// No status here indicates current validity, eligibility or a selection.
pub fn inspect(config: &Config, bytes: &[u8]) -> Result<Value, Unavailable> {
    if bytes.len() > readback::MAX_BYTES {
        return Err(Unavailable);
    }
    let request = strict_json(bytes).map_err(|_| Unavailable)?;
    let pins = request["attempts"].as_array().ok_or(Unavailable)?;
    if request.as_object().ok_or(Unavailable)?.len() != 3
        || request["profile"] != PROFILE
        || pins.len() != 2
        || !pins.iter().all(Value::is_object)
    {
        return Err(Unavailable);
    }
    let [left, right]: [Pin; 2] =
        serde_json::from_value(request["attempts"].clone()).map_err(|_| Unavailable)?;
    if left.execution == right.execution || left.fingerprint == right.fingerprint {
        return Err(Unavailable);
    }
    let agreement =
        readback::reopen_chain(&config.data_dir.join("psyche.sqlite3"), &request["chain"])?;
    let reopen = |pin: Pin| {
        let evidence = history::reopen(config, &agreement, &pin.execution)?;
        if evidence.attempt().retained != Some(pin.fingerprint) {
            return Err(Unavailable);
        }
        Ok(evidence)
    };
    let (first, second) = (reopen(left)?, reopen(right)?);
    if first.mapping().embodiment == second.mapping().embodiment
        || first.observation().attempt == second.observation().attempt
        || first.observation().interruption.trace == second.observation().interruption.trace
    {
        return Err(Unavailable);
    }
    let (a, b) = (first.attempt(), second.attempt());
    check_pair(&a, &b)?;
    let scope = &a.registration.scope;
    Ok(json!({
        "profile": PROFILE,
        "status": "historical",
        "agreement": agreement.key(),
        "criteria": scope.criteria,
        "dependencies": scope.dependencies,
        "target": scope.target,
        "expected": scope.expected,
        "conditions": a.conditions,
        "same_output": scope.artifact == b.registration.scope.artifact,
        "attempts": [describe(&first), describe(&second)]
    }))
}
