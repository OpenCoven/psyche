//! Joint offline reader for the pinned draft assembly. No issuer, worker or writable operation.
mod measurement;

use psyche_core::{
    contracts::strict_json,
    digest::{Sha256Digest, digest},
};
use psyche_coven::automation::{Pin, Trust};
use psyche_runtime::automation::mission::{Plan, Refusal, recover};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    op: String,
    plan: Plan,
    pin: Pin,
    anchor: Sha256Digest,
    checkpoint: Option<Sha256Digest>,
    witness: Option<measurement::Witness>,
}

fn reference(value: Value) -> Result<Reference, Refusal> {
    // Never downgrade replay or measurement to an initial observation.
    if ["checkpoint", "witness"]
        .iter()
        .any(|key| value.get(key).is_some_and(Value::is_null))
    {
        return Err(Refusal::Unsupported);
    }
    let r: Reference = serde_json::from_value(value).map_err(|_| Refusal::Unsupported)?;
    match (r.op.as_str(), &r.checkpoint, &r.witness) {
        ("observe", None, None)
        | ("replay" | "participants", Some(_), None)
        | ("measure", Some(_), Some(_)) => Ok(r),
        _ => Err(Refusal::Unsupported),
    }
}

// Recover has already verified the producer, assignment set and host claims.
// Resolve names only from the exact bytes committed by that observation.
fn participants(root: &std::path::Path, mission: &Value) -> Result<Value, Refusal> {
    let e = &mission["producerEvidence"];
    if e["status"] == "unobserved" {
        return Err(Refusal::Missing);
    }
    let raw = psyche_store::automation::invocation_packet(
        &root.join("restored"),
        e["producer"].as_str().ok_or(Refusal::Unverified)?,
        e["invocation"].as_str().ok_or(Refusal::Unverified)?,
    )
    .map_err(|_| Refusal::Unavailable)?
    .ok_or(Refusal::Stale)?;
    participant_view(mission, &raw)
}

fn participant_view(mission: &Value, raw: &[u8]) -> Result<Value, Refusal> {
    let e = &mission["producerEvidence"];
    if e["packet"] != Sha256Digest::from_raw_bytes(raw).as_str() {
        return Err(Refusal::Stale);
    }
    let packet = strict_json(raw).map_err(|_| Refusal::Unverified)?;
    let enrolled = packet["invocation"]["workerEnrollment"]["workers"]
        .as_array()
        .ok_or(Refusal::Unverified)?;
    let mut rows = Vec::new();
    for (index, role) in ["implementer", "reviewer"].into_iter().enumerate() {
        let worker = enrolled
            .iter()
            .find(|w| w["role"] == role)
            .ok_or(Refusal::Unverified)?;
        let find = |field: &str| {
            e[field]
                .as_array()?
                .iter()
                .find(|record| record["role"] == role)
        };
        let result = find("workers");
        let claim = find("claims");
        let assignment = result
            .map(|r| &r["assignment"])
            .or_else(|| (role == "implementer").then_some(&e["implementerAssignment"]));
        let entry = result
            .map(|r| &r["entry"])
            .or_else(|| claim.map(|c| &c["localEntryDigest"]));
        rows.push(json!({
            "role":role,"lane":mission[role],"familiar":mission["familiarIds"][index],
            "worker":worker["id"],"executableDigest":worker["executableDigest"],
            "claimObserved":claim.is_some() || result.is_some(),"localEntryDigest":entry,
            "assignment":assignment,"outcome":result.map(|r| &r["outcome"])
        }));
    }
    Ok(json!({
        "profile":"psyche.mission.participants.v1","authority":"none","redispatch":false,
        "task":mission["task"],"attempt":mission["attempt"],"anchor":mission["anchor"],
        "checkpoint":mission["checkpoint"],"execution":e["execution"],"packet":e["packet"],
        "participants":rows
    }))
}

fn inspect() -> Result<Value, Refusal> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().ok_or(Refusal::Missing)?);
    if !path.is_absolute() || args.next().is_some() {
        return Err(Refusal::Unsupported);
    }
    let mut data = Vec::new();
    io::stdin()
        .take(8193)
        .read_to_end(&mut data)
        .map_err(|_| Refusal::Unavailable)?;
    if data.len() > 8192 {
        return Err(Refusal::Unsupported);
    }
    let value = strict_json(&data).map_err(|_| Refusal::Conflict)?;
    let producer = value["pin"]["producerInstance"]
        .as_str()
        .ok_or(Refusal::Missing)?
        .to_owned();
    let r = reference(value)?;
    // Even before the reservation exists the original plan fixes the issuer.
    if digest(&r.pin).map_err(|_| Refusal::Unverified)? != r.plan.producer_pin {
        return Err(Refusal::Unverified);
    }
    let trust = Trust {
        allow_fresh: false,
        allow_retention_report: false,
        pins: vec![r.pin],
    };
    match (r.checkpoint, r.witness) {
        (Some(checkpoint), Some(witness)) => measurement::inspect(
            &path,
            &r.plan,
            &r.anchor,
            &trust,
            &producer,
            &checkpoint,
            &witness,
        ),
        (checkpoint, None) => {
            let mission = recover(
                &path.join("canonical.sqlite3"),
                &path.join("restored"),
                &r.plan,
                &r.anchor,
                &trust,
                &producer,
                checkpoint.as_ref(),
            )?;
            if r.op == "participants" {
                participants(&path, &mission)
            } else {
                Ok(mission)
            }
        }
        _ => Err(Refusal::Unsupported),
    }
}

fn main() -> ExitCode {
    match inspect() {
        Ok(view) => {
            println!("{view}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            println!(
                "{}",
                json!({"refusal":reason,"authority":"none","redispatch":false})
            );
            ExitCode::from(5)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrollment_is_not_entry_and_roles_are_not_positional() -> Result<(), Refusal> {
        let packet = json!({"invocation":{"workerEnrollment":{"workers":[
            {"role":"reviewer","id":"examiner","executableDigest":"right"},
            {"role":"implementer","id":"builder","executableDigest":"left"}
        ]}}});
        let raw = packet.to_string();
        let mission = json!({"producerEvidence":{
            "packet":Sha256Digest::from_raw_bytes(raw.as_bytes()),
            "claims":[{"role":"implementer","localEntryDigest":"observed"}]
        }});
        let report = participant_view(&mission, raw.as_bytes())?;
        let rows = &report["participants"];
        assert_eq!(rows[0]["worker"], "builder");
        assert_eq!(rows[0]["localEntryDigest"], "observed");
        assert!(rows[0]["outcome"].is_null());
        assert_eq!(rows[1]["worker"], "examiner");
        assert_eq!(rows[1]["claimObserved"], false);
        assert!(rows[1]["localEntryDigest"].is_null());
        assert_eq!(participant_view(&mission, b"{}"), Err(Refusal::Stale));
        Ok(())
    }
}
