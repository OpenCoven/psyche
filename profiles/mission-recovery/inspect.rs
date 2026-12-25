//! Joint offline reader for the pinned draft assembly. No issuer, worker or writable operation.
mod measurement;

use psyche_core::{contracts::strict_json, digest::Sha256Digest};
use psyche_coven::automation::{Pin, Trust};
use psyche_runtime::automation::mission::{Plan, Refusal};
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
    checkpoint: Sha256Digest,
    witness: measurement::Witness,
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
    let r: Reference = serde_json::from_value(value).map_err(|_| Refusal::Unsupported)?;
    if r.op != "measure" {
        return Err(Refusal::Unsupported);
    }
    let trust = Trust {
        allow_fresh: false,
        allow_retention_report: false,
        pins: vec![r.pin],
    };
    measurement::inspect(
        &path,
        &r.plan,
        &r.anchor,
        &trust,
        &producer,
        &r.checkpoint,
        &r.witness,
    )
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
