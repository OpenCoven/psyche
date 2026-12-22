//! Offline inspection and opt-in retention. No launch path and no live enrollment.
use psyche_config::Config;
use psyche_core::{
    contracts::strict_json,
    digest::Sha256Digest as Hash,
    repair::{PROFILE, Refusal, evaluate, normalize},
};
use psyche_coven::automation::verify_repair_signature;
use psyche_store::automation::{Error, repair as cache};
use serde_json::Value;

/// Upper bound for one signed observation or a tip request.
pub const MAX_BYTES: usize = 16 * 1024;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    subject: Hash,
    #[serde(default)]
    record: bool,
}

/// Inspect using a separately retained tip or append a single signed observation.
/// Every invocation reconstructs the complete history before returning any projection.
pub fn run(config: &Config, raw: &[u8], record: bool) -> Result<Value, Refusal> {
    let pin: Pin = config
        .extensions
        .get(PROFILE)
        .map_err(|_| Refusal::ProfileDisabled)?
        .ok_or(Refusal::ProfileDisabled)?;
    if record && !pin.record {
        return Err(Refusal::ProfileDisabled);
    }
    if raw.len() > MAX_BYTES {
        return Err(Refusal::Malformed);
    }
    let mut rows =
        cache::snapshot(&config.data_dir, &pin.subject).map_err(|_| Refusal::Unavailable)?;
    let mut extend = false;
    let mut expected = None;
    if record {
        let next = normalize(raw)?;
        if !rows.contains(&next) {
            rows.push(next);
            extend = true;
        }
    } else {
        let request = strict_json(raw).map_err(|_| Refusal::Malformed)?;
        if request["profile"] != PROFILE {
            return Err(Refusal::Unsupported);
        }
        if request.as_object().map(|m| m.len()) != Some(2) {
            return Err(Refusal::Malformed);
        }
        expected = Some(
            serde_json::from_value::<Hash>(request["tip"].clone())
                .map_err(|_| Refusal::Malformed)?,
        );
    }
    let checked = evaluate(&pin.subject, &rows, verify_repair_signature)?;
    if expected.is_some_and(|h| h != checked.tip) {
        return Err(Refusal::Correlation);
    }
    if extend {
        cache::append(&config.data_dir, &pin.subject, &rows, &checked).map_err(|e| match e {
            Error::Conflict => Refusal::Conflict,
            _ => Refusal::Unavailable,
        })?;
    }
    Ok(checked.view)
}
