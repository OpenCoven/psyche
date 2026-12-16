//! One opt-in, bounded stdio transformation. No file, network, subprocess or
//! credential interface. The supervisor is responsible for runtime isolation,
//! checking the echoed bindings, staging the output and independent verification.
use crate::automation::pair_worker::{read_frame, write_frame};
use psyche_core::{
    contracts::strict_json,
    digest::{Sha256Digest, canonical_bytes},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

#[derive(Deserialize, Serialize)]
enum Profile {
    #[serde(rename = "psyche.rehearsal.read-only.v1")]
    ReadOnly,
}

#[derive(Deserialize, Serialize, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Strategy {
    Direct,
    Staged,
}

#[derive(Deserialize, Serialize, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Scenario {
    Startup,
    Schema,
    Compatibility,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    profile: Profile,
    attempt: Sha256Digest,
    strategy: Strategy,
    scenario: Scenario,
    input: String,
    input_digest: Sha256Digest,
}

fn refused() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "rehearsal refused")
}

fn schema(input: &str, strategy: Strategy) -> Option<String> {
    let mut lines = input.lines();
    if lines.next()? != "id,usd" {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut ids = BTreeSet::new();
    let mut output = String::from("id,cents\n");
    for row in lines {
        let (id, price) = row.split_once(',')?;
        let (units, cents) = price.split_once('.')?;
        if !digits(id) || !ids.insert(id) || !digits(units) || !digits(cents) || cents.len() != 2 {
            return None;
        }
        let amount = match strategy {
            Strategy::Direct => format!("{units}{cents}").parse::<u64>().ok()?,
            Strategy::Staged => units
                .parse::<u64>()
                .ok()?
                .checked_mul(100)?
                .checked_add(cents.parse().ok()?)?,
        };
        output.push_str(id);
        output.push(',');
        output.push_str(&amount.to_string());
        output.push('\n');
    }
    (!ids.is_empty()).then_some(output)
}

fn transform(request: &Request) -> Option<String> {
    if request.input.len() > 4096
        || Sha256Digest::from_raw_bytes(request.input.as_bytes()) != request.input_digest
    {
        return None;
    }
    if matches!(request.scenario, Scenario::Schema) {
        return schema(&request.input, request.strategy);
    }
    let mut doc = strict_json(request.input.as_bytes()).ok()?;
    let fields = doc.as_object_mut()?;
    if fields.len() != 3 {
        return None;
    }
    let text = |v: &Value| {
        v.as_str()
            .is_some_and(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
    };
    match request.scenario {
        Scenario::Startup => {
            if fields.get("version")?.as_u64()? != 1
                || !text(fields.get("name")?)
                || fields.remove("account")? != json!({"required":true})
            {
                return None;
            }
            match request.strategy {
                Strategy::Direct => {
                    fields.insert("mode".into(), json!("local"));
                    fields.insert("version".into(), json!(2));
                }
                Strategy::Staged => {
                    doc = json!({"mode":"local","name":fields.get("name")?,"version":2})
                }
            }
        }
        Scenario::Compatibility => {
            let proof = fields.remove("proof")?;
            if !text(fields.get("component")?)
                || fields.get("status")? != "pending"
                || proof.as_object()?.len() != 2
                || proof.get("observed")? != "simulator"
            {
                return None;
            }
            let revision = proof.get("revision")?.as_u64()?;
            // A simulated observation never establishes device support.
            match request.strategy {
                Strategy::Direct => {
                    fields.insert("status".into(), json!("unverified"));
                    fields.insert("source".into(), json!(revision));
                    fields.insert("publishable".into(), json!(false));
                }
                Strategy::Staged => {
                    doc = json!({"component":fields.get("component")?,
                    "status":"unverified","source":revision,"publishable":false})
                }
            }
        }
        Scenario::Schema => return None,
    }
    String::from_utf8(canonical_bytes(&doc).ok()?).ok()
}

/// Transform a single strict request and exit. The output is a proposal only.
pub fn run() -> io::Result<()> {
    let frame: Request = read_frame(&mut io::stdin().lock())?;
    let artifact = transform(&frame)
        .filter(|value| value.len() <= 4096)
        .ok_or_else(refused)?;
    let digest = Sha256Digest::from_raw_bytes(artifact.as_bytes());
    write_frame(
        &mut io::stdout().lock(),
        &json!({
            "profile":frame.profile,"attempt":frame.attempt,"strategy":frame.strategy,
            "scenario":frame.scenario,"inputDigest":frame.input_digest,
            "artifact":artifact,"artifactDigest":digest
        }),
    )
}
