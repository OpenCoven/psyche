//! Historical projection only. Caller-supplied pins carry no authority.
use super::{Agreement, RecordId, Sha256Digest, Store, Unavailable};
use psyche_core::contracts::strict_json;
use serde_json::{Value, json};
use std::path::Path;

const PROFILE: &str = "psyche.finite-readback.v1";
/// Maximum input size, including whitespace.
pub const MAX_BYTES: usize = 16 * 1024;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    intent: RecordId,
    fingerprint: Sha256Digest,
}

/// Check every predecessor and return only the final historical terms.
/// No inference is made about the latest revision, acceptance or spending.
pub fn inspect(path: &Path, bytes: &[u8]) -> Result<Value, Unavailable> {
    if bytes.len() > MAX_BYTES {
        return Err(Unavailable);
    }
    let request = strict_json(bytes).map_err(|_| Unavailable)?;
    let fields = request.as_object().ok_or(Unavailable)?;
    if fields.len() != 2 || request["profile"] != PROFILE {
        return Err(Unavailable);
    }
    let last = reopen_chain(path, &request["chain"])?;
    Ok(json!({
        "profile": PROFILE,
        "status": "historical",
        "fingerprint": last.key(),
        "terms": last.terms()
    }))
}

pub(crate) fn reopen_chain(path: &Path, chain: &Value) -> Result<Agreement, Unavailable> {
    let chain = chain.as_array().ok_or(Unavailable)?;
    if !(1..=32).contains(&chain.len()) || !chain.iter().all(Value::is_object) {
        return Err(Unavailable);
    }
    let links: Vec<Link> =
        serde_json::from_value(Value::Array(chain.clone())).map_err(|_| Unavailable)?;
    Store::inspect_existing(path, |store| {
        let mut previous = None;
        for link in links {
            previous = Some(Agreement::reopen(
                store,
                &link.intent,
                &link.fingerprint,
                previous.as_ref(),
            )?);
        }
        previous.ok_or(Unavailable)
    })
    .map_err(|_| Unavailable)?
    .ok_or(Unavailable)?
}
