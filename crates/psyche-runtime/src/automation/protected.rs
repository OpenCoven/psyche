//! Negotiated protected mutation on a verified pair's retained verifier lane.
use super::*;
use psyche_coven::automation::protected::Step;
use psyche_store::automation::protected as ledger;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    enabled: bool,
}

fn configuration(config: &Config) -> Result<Configuration, Error> {
    config
        .extensions
        .get("psyche.automation.protected-step.v1")
        .map_err(|_| Error::Trust)?
        .ok_or(Error::Trust)
}

pub(super) fn count(config: &Config, trust: &Trust) -> Result<Value, Error> {
    let settings = configuration(config)?;
    Ok(
        json!({"status":"observed","profile":wire::protected::PROFILE,"freshAdmission":settings.enabled && trust.allow_fresh,"count":ledger::count(&config.data_dir)?}),
    )
}

fn require(ok: bool) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(wire::Error::Conflict.into())
    }
}

// Automation runs on Unix and the stores require a local filesystem. Lock the existing
// directory inode so cold recovery requires no extra file and read-only opens stay read-only.
// Dropping the last descriptor (including on process exit) releases the advisory lock.
pub(super) fn view_lock(dir: &Path, write: bool) -> Result<std::fs::File, Error> {
    let file = std::fs::File::open(dir).map_err(|_| store::Error::Storage)?;
    if write {
        file.lock()
    } else {
        file.lock_shared()
    }
    .map_err(|_| store::Error::Storage)?;
    Ok(file)
}

fn parent(dir: &Path, trust: &Trust, step: &Step, bytes: &[u8]) -> Result<(), Error> {
    let c = &step.correlation;
    let packet = Packet::verify(bytes, trust, OffsetDateTime::now_utc())?;
    require(
        packet.pin_bytes()? == step.original_pin
            && packet.workers().is_some()
            && packet.identity()? == (&c.producer_instance, &c.invocation_id, &c.attempt_id),
    )?;
    let original = process(dir, trust, None, &packet, Action::ProtectedParent)?;
    require(
        matches!(
            original["status"].as_str(),
            Some("result_available" | "verified")
        ) && original["executionId"] == c.graph_id
            && original["result"]["workers"][1]["assignmentDigest"] == c.lane_id,
    )
}

pub(super) fn run(
    config: &Config,
    trust: &Trust,
    bytes: &[u8],
    lookup: bool,
) -> Result<Value, Error> {
    let settings = configuration(config)?;
    let dir = &config.data_dir;
    let now = OffsetDateTime::now_utc();
    let step = Step::verify(bytes, trust, now)?;
    let c = &step.correlation;
    let parent_packet = store::original_packet(dir, &c.graph_id)?.ok_or(Error::Missing)?;
    let _view = view_lock(dir, !lookup && settings.enabled && trust.allow_fresh)?;
    parent(dir, trust, &step, &parent_packet)?;
    let existing = ledger::lookup(dir, &c.graph_id)?;
    let pending = match &existing {
        Some(r) => {
            let original = Step::verify(&r.pending, trust, now)?;
            require(
                original.decision_ref.is_none()
                    && original.correlation == *c
                    && original.original_pin == step.original_pin
                    && original.issued <= step.issued,
            )?;
            if step.decision_ref.is_none() {
                require(original.packet == step.packet)?;
            }
            original
        }
        None if lookup || step.decision_ref.is_some() => return Err(Error::Missing),
        None => Step::verify(bytes, trust, now)?,
    };
    let id = identity(&pending);
    let record = if lookup {
        require(step.decision_ref.is_none())?;
        existing.ok_or(Error::Missing)?
    } else {
        if !settings.enabled || !trust.allow_fresh {
            return Err(Error::Disabled);
        }
        if let Some(record) = &existing
            && record.applied.as_deref() == Some(step.packet.as_slice())
        {
            observation(dir, trust, &pending, record)?;
            return Err(store::Error::Consumed.into());
        }
        if !step.fresh(now) || !pending.fresh(now) {
            return Err(wire::Error::Expired.into());
        }
        ledger::apply(
            dir,
            &id,
            &pending.packet,
            step.decision_ref
                .as_deref()
                .map(|reference| ledger::Decision {
                    reference,
                    packet: &step.packet,
                    issued: step.issued,
                }),
            |at| step.fresh(at) && pending.fresh(at),
        )?
    };
    let (applied, _) = observation(dir, trust, &pending, &record)?;
    Ok(
        json!({"status":if applied.is_some() {"applied"} else {"pending"}, "graphId":c.graph_id,"laneId":c.lane_id,"stepId":c.step_id,"approvalRef":c.approval_ref,"attemptId":c.attempt_id,"decisionRef":applied.and_then(|r|r.decision_ref)}),
    )
}

fn identity(pending: &Step) -> ledger::Identity<'_> {
    let c = &pending.correlation;
    ledger::Identity {
        producer: &c.producer_instance,
        invocation: &c.invocation_id,
        attempt: &c.attempt_id,
        graph: &c.graph_id,
        lane: &c.lane_id,
        step: &c.step_id,
        approval: &c.approval_ref,
        issued: pending.issued,
        expires: pending.expires,
        request_digest: &c.request_digest,
        scope_digest: &c.scope_digest,
    }
}

fn observation(
    dir: &Path,
    trust: &Trust,
    pending: &Step,
    record: &ledger::Record,
) -> Result<(Option<Step>, Option<OffsetDateTime>), Error> {
    let c = &pending.correlation;
    let id = identity(pending);
    let now = OffsetDateTime::now_utc();
    let applied = record
        .applied
        .as_deref()
        .map(|raw| Step::verify(raw, trust, now))
        .transpose()?;
    let decision = applied.as_ref().and_then(|r| {
        r.decision_ref.as_deref().map(|reference| ledger::Decision {
            reference,
            packet: &r.packet,
            issued: r.issued,
        })
    });
    let consumed_at = ledger::observe(dir, &id, decision.as_ref())?;
    if let Some(r) = &applied {
        require(
            r.correlation == *c
                && r.original_pin == pending.original_pin
                && r.decision_ref.is_some()
                && r.issued >= pending.issued
                && r.issued < pending.expires,
        )?;
    }
    require(applied.is_some() == consumed_at.is_some())?;
    Ok((applied, consumed_at))
}

pub(super) fn recover(
    dir: &Path,
    trust: &Trust,
    packet: &Packet,
    execution: &str,
    result: &Value,
    record: &ledger::Record,
) -> Result<Option<OffsetDateTime>, Error> {
    let pending = Step::verify(&record.pending, trust, OffsetDateTime::now_utc())?;
    let c = &pending.correlation;
    require(
        pending.decision_ref.is_none()
            && packet.pin_bytes()? == pending.original_pin
            && packet.identity()? == (&c.producer_instance, &c.invocation_id, &c.attempt_id)
            && c.graph_id == execution
            && result["workers"][1]["assignmentDigest"] == c.lane_id,
    )?;
    let (_, time) = observation(dir, trust, &pending, record)?;
    time.map(|committed| {
        // Producer receipt timestamps use millisecond precision.
        let ms =
            i64::try_from(committed.unix_timestamp_nanos() / 1_000_000).map_err(|_| Error::Host)?;
        at_millis(ms)
    })
    .transpose()
}
