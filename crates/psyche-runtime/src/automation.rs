//! Owner-local, once-reserved SHA-256 execution and offline receipt recovery.
use psyche_config::Config;
use psyche_core::{contracts::strict_json, digest::canonical_bytes};
use psyche_coven::automation::{self as wire, Challenge, Packet, Permit, Terminal, Trust};
use psyche_store::automation::{self as store, Association, HostEntry, Reservation};
use serde_json::{Value, json};
use std::path::Path;
use time::OffsetDateTime;

/// The only actions the opt-in operator bridge supports.
#[derive(Debug, Clone, Copy)]
pub enum Operation<'a> {
    /// Authorize and reserve a fresh invocation, or inspect its original mapping.
    Adopt(&'a Path),
    /// Inspect only the original association, host observation and any retained receipt.
    Lookup(&'a Path),
    /// Verify and retain a terminal receipt with its exact host result.
    Verify(&'a Path),
    /// Count entries at the host independently of results.
    HostCount,
}

/// Stable, payload-free refusals across transport, trust and storage.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Disabled or malformed trust configuration.
    #[error("trust_unavailable")]
    Trust,
    /// The owner suspended fresh admissions while preserving recovery.
    #[error("admissions_disabled")]
    Disabled,
    /// Local packet-file transport requires a supported descriptor-based reader.
    #[error("unsupported_platform")]
    Platform,
    /// Packet failed authentication, correlation or grant validation.
    #[error(transparent)]
    Packet(#[from] wire::Error),
    /// Durable state could not establish the claimed outcome.
    #[error(transparent)]
    Store(#[from] store::Error),
    /// No mapping exists.
    #[error("not_found")]
    Missing,
    /// The transport input is unsupported or is not a bounded regular file.
    #[error("packet_unavailable")]
    Input,
    /// A previously unseen execution needs an interactive authorization from the installed producer.
    #[error("live_authorization_required")]
    Live,
    /// The producer closed or failed the bounded interactive exchange.
    #[error("live_authorization_unavailable")]
    Exchange,
    /// Host evidence could not be decoded safely.
    #[error("invalid_host_evidence")]
    Host,
}

/// Runs one local operation, returning a bounded operator projection.
pub fn run(
    config: &Config,
    op: Operation<'_>,
    exchange: Option<LiveExchange>,
) -> Result<Value, Error> {
    let trust: Trust = config
        .extensions
        .get(wire::AUDIENCE)
        .map_err(|_| Error::Trust)?
        .ok_or(Error::Trust)?;
    if trust.pins.is_empty() {
        return Err(Error::Trust);
    }
    if !cfg!(unix) {
        return Err(Error::Platform);
    }
    dispatch(&config.data_dir, &trust, op, exchange)
}

/// Bounded challenge/response transport. The signed reply is verified before any reservation.
pub type LiveExchange = fn(&str) -> Result<Vec<u8>, Error>;

fn at_millis(ms: i64) -> Result<OffsetDateTime, Error> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).map_err(|_| Error::Host)
}

fn dispatch(
    dir: &Path,
    trust: &Trust,
    op: Operation<'_>,
    exchange: Option<LiveExchange>,
) -> Result<Value, Error> {
    let read = |path: &Path| {
        crate::snapshot::read(path, psyche_core::contracts::MAX_DOCUMENT_BYTES as u64)
            .map_err(|_| Error::Input)
    };
    match op {
        Operation::Adopt(raw) | Operation::Lookup(raw) => {
            let packet = Packet::verify(&read(raw)?, trust, OffsetDateTime::now_utc())?;
            process(
                dir,
                trust,
                &packet,
                None,
                matches!(op, Operation::Adopt(_)),
                exchange,
            )
        }
        Operation::Verify(raw) => {
            let terminal = Terminal::verify(&read(raw)?, trust, OffsetDateTime::now_utc())?;
            process(dir, trust, &terminal.packet, Some(&terminal), false, None)
        }
        Operation::HostCount => {
            let mut descriptors = vec!["sha256-text.1"];
            if trust.allow_retention_report && trust.allow_fresh {
                descriptors.push("retention-report.1");
            }
            Ok(
                json!({"status":"observed","profile":wire::PROFILE,"audience":wire::AUDIENCE,"freshAdmission":wire::LIVE_PROFILE,"operationDescriptors":descriptors,"count":store::host_count(dir)?}),
            )
        }
    }
}

fn process(
    dir: &Path,
    trust: &Trust,
    packet: &Packet,
    terminal: Option<&Terminal>,
    adopt: bool,
    exchange: Option<LiveExchange>,
) -> Result<Value, Error> {
    let bytes = packet.bytes()?;
    let pin = packet.pin_bytes()?;
    let (producer, invocation, attempt) = packet.identity()?;
    let assoc = Association {
        producer,
        invocation,
        attempt,
        packet: &bytes,
        pin: &pin,
    };
    let reservation = match store::lookup(dir, &assoc)? {
        Some(existing) => existing,
        None if !adopt => return Err(Error::Missing),
        None if !trust.allow_fresh
            || (packet.is_retention_report() && !trust.allow_retention_report) =>
        {
            return Err(Error::Disabled);
        }
        None if !packet.fresh(OffsetDateTime::now_utc()) => return Err(wire::Error::Expired.into()),
        None => {
            let exchange = exchange.ok_or(Error::Live)?;
            let challenge = Challenge::new()?;
            let raw = exchange(challenge.nonce())?;
            let permit = challenge.answer(packet, &raw, OffsetDateTime::now_utc())?;
            store::reserve(dir, &assoc, permit.bytes(), |ms| {
                at_millis(ms).is_ok_and(|at| permit.fresh(packet, at))
            })?
        }
    };
    let id = &reservation.execution;
    packet.check_original_pin(&reservation.original_pin)?;
    let permit = Permit::verify(
        packet,
        &reservation.permit,
        at_millis(reservation.admitted_ms)?,
    )?;
    if reservation.first && run_host(dir, id, packet, &assoc, &permit).is_err() {
        return Ok(uncertain(&reservation));
    }
    let raw = match store::host_result(dir, id, &assoc) {
        Ok(Some(raw)) => raw,
        Ok(None) | Err(store::Error::Storage) => return Ok(uncertain(&reservation)),
        Err(e) => return Err(e.into()),
    };
    let result = strict_json(&raw).map_err(|_| Error::Host)?;
    packet.check_result(id, &result)?;
    let mut report = json!({"status":"result_available","executionId":id,"result":result,"pinDigest":packet.pin_digest()?});
    // A retained verdict is never cached as a boolean. Revalidate the full signed terminal packet.
    let original = reservation
        .receipt
        .as_deref()
        .map(|raw| Terminal::verify(raw, trust, OffsetDateTime::now_utc()))
        .transpose()?;
    for verified in original.iter().chain(terminal) {
        if verified.packet.bytes()? != bytes {
            return Err(wire::Error::Conflict.into());
        }
        verified.after_admission(at_millis(reservation.admitted_ms)?)?;
        verified.check_host(&result)?;
        report["status"] = json!("verified");
        report["receiptId"] = json!(verified.receipt_id()?);
    }
    if let Some(verified) = terminal {
        store::retain(dir, &assoc, id, &verified.bytes()?)?;
    }
    Ok(report)
}

fn uncertain(res: &Reservation) -> Value {
    json!({"status":"indeterminate","executionId":res.execution})
}

fn run_host(
    dir: &Path,
    id: &str,
    packet: &Packet,
    association: &Association<'_>,
    permit: &Permit,
) -> Result<(), Error> {
    // The append commits before the first operation on user bytes. A dead host leaves an entry, never a fabricated result.
    let entry = HostEntry::enter(dir, id, association, || {
        permit.fresh(packet, OffsetDateTime::now_utc())
    })?;
    let result = canonical_bytes(&packet.observed_result(id)?).map_err(|_| Error::Host)?;
    entry.finish(&result)?;
    Ok(())
}
