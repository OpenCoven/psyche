//! Internal owner API for opt-in, historical rehearsal evidence.
//!
//! A trusted supervisor supplies observations before checker dispatch. The
//! signed invocation commits to those bytes. Neither that signature nor the
//! digest checker authenticates the supervisor or proves containment.
//! There is no admission, worker enrollment, current read or selection here.
use super::{Attempt, Conditions, Measurements};
use crate::{
    automation::checker::{self, Historical, Registration, Scope},
    finite::{Agreement, Mapping, OwnerSubject, SUBJECT, Unavailable},
};
use psyche_config::Config;
use psyche_core::digest::{Sha256Digest as Hash, canonical_bytes, digest};
use psyche_coven::automation::{AUDIENCE, Packet, Terminal, Trust};
use psyche_store::automation::{
    self as store, Association,
    rehearsal::{self, Seal},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

const PROFILE: &str = "psyche.rehearsal.observation.v1";
type Result<T> = std::result::Result<T, Unavailable>;

/// Bounded interruption receipt supplied by the supervisor. No raw file
/// contents, subprocess output or controller credentials enter this record.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interruption {
    /// Independent host trace, including the attempt and forced stop boundary.
    pub trace: Hash,
    /// Target before the interrupted scratch experiment.
    pub original: Hash,
    /// Incomplete output at the forced stop.
    pub partial: Hash,
    /// Target visible immediately after that stop.
    pub interrupted: Hash,
    /// Output visible after recovery.
    pub recovered: Hash,
}

impl Interruption {
    /// Commitment to retain with the measurements of this intervention.
    pub fn fingerprint(&self) -> Result<Hash> {
        digest(&("psyche.rehearsal.interruption.v1", self)).map_err(unavailable)
    }
}

/// Typed owner input. No value may be populated from guest assertions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// Independent supervisor attempt identity, distinct for every launch.
    pub attempt: Hash,
    /// Strategy and executable.
    pub implementation: Hash,
    /// Immutable inputs and resource ceilings.
    pub conditions: Conditions,
    /// Host-observed resources and interruption evidence.
    pub measurement: Measurements,
    /// The exact receipt referenced by those measurements.
    pub interruption: Interruption,
    /// Exact vector of dependency revisions.
    pub dependencies: Hash,
    /// Original target identity and revision.
    pub target: Hash,
    /// Digest of the candidate bytes retained in the checker packet.
    pub artifact: Hash,
    /// Independently accepted expected digest.
    pub expected: Hash,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    profile: String,
    agreement: Hash,
    observation: Observation,
}

fn unavailable<T>(_: T) -> Unavailable {
    Unavailable
}

fn owner(agreement: &Agreement) -> Result<OwnerSubject> {
    let value = agreement
        .intent()
        .constraints
        .get(SUBJECT)
        .ok_or(Unavailable)?;
    let subject: OwnerSubject = serde_json::from_value(value.clone()).map_err(unavailable)?;
    if subject.pin()? != agreement.terms().familiar {
        return Err(Unavailable);
    }
    Ok(subject)
}

impl Observation {
    fn encode(&self, agreement: &Agreement) -> Result<Vec<u8>> {
        if self.conditions.elapsed_limit_ms == 0
            || self.conditions.memory_limit_bytes == 0
            || self.measurement.elapsed_ms == 0
            || self.measurement.peak_bytes == 0
            || self.interruption.original != self.conditions.original
            || self.interruption.interrupted != self.measurement.interrupted
            || self.interruption.recovered != self.measurement.recovered
            || self.interruption.fingerprint()? != self.measurement.recovery_receipt
        {
            return Err(Unavailable);
        }
        canonical_bytes(&Sample {
            profile: PROFILE.into(),
            agreement: agreement.key().clone(),
            observation: self.clone(),
        })
        .map_err(unavailable)
    }

    /// Derive the exact signed adoption key before requesting a check. This
    /// commits to the sample and accepted intent without authorizing a check.
    pub fn invocation(&self, agreement: &Agreement) -> Result<String> {
        owner(agreement)?;
        rehearsal::invocation(&self.encode(agreement)?).map_err(unavailable)
    }
}

struct Original {
    packet: Packet,
    mapping: Mapping,
    bytes: Vec<u8>,
    pin: Vec<u8>,
    receipt: Option<Vec<u8>>,
    trust: Trust,
}
impl Original {
    fn load(config: &Config, agreement: &Agreement, execution: &str) -> Result<Self> {
        let trust: Trust = config
            .extensions
            .get(AUDIENCE)
            .map_err(unavailable)?
            .ok_or(Unavailable)?;
        let dir = &config.data_dir;
        let bytes = store::original_packet(dir, execution)
            .map_err(unavailable)?
            .ok_or(Unavailable)?;
        let packet =
            Packet::verify(&bytes, &trust, OffsetDateTime::now_utc()).map_err(unavailable)?;
        let (producer, invocation, attempt) = packet.identity().map_err(unavailable)?;
        let parent = store::lookup(
            dir,
            &Association {
                producer,
                invocation,
                attempt,
                packet: &bytes,
                pin: &packet.pin_bytes().map_err(unavailable)?,
            },
        )
        .map_err(unavailable)?
        .ok_or(Unavailable)?;
        packet
            .check_original_pin(&parent.original_pin)
            .map_err(unavailable)?;
        let subject = owner(agreement)?;
        let (principal, embodiment) = packet.subject().map_err(unavailable)?;
        if parent.execution != execution
            || parent.continuation.is_some()
            || packet.bytes().map_err(unavailable)? != bytes
            || packet.dispatch_identity().map_err(unavailable)? != subject.dispatch
            || principal != agreement.terms().principal
            || digest(packet.workers().ok_or(Unavailable)?).map_err(unavailable)?
                != agreement.terms().checker
        {
            return Err(Unavailable);
        }
        let mapping = Mapping {
            owner: subject,
            packet: Hash::from_raw_bytes(&bytes),
            embodiment,
        };
        Ok(Self {
            packet,
            bytes,
            mapping,
            pin: parent.original_pin,
            receipt: parent.receipt,
            trust,
        })
    }
    fn association(&self) -> Result<Association<'_>> {
        let (producer, invocation, attempt) = self.packet.identity().map_err(unavailable)?;
        Ok(Association {
            producer,
            invocation,
            attempt,
            packet: &self.bytes,
            pin: &self.pin,
        })
    }
    fn check(&self, agreement: &Agreement, observed: &Observation) -> Result<()> {
        if self.packet.expected_digest() != Some(observed.expected.as_str())
            || Hash::from_raw_bytes(self.packet.input().map_err(unavailable)?) != observed.artifact
            || self.association()?.invocation != observed.invocation(agreement)?
        {
            return Err(Unavailable);
        }
        Ok(())
    }
}

/// Record only while the original checker reservation is open. Supply the
/// independently resolved mapping and exact sample committed before dispatch.
/// This step cannot run a worker or reconstruct a missing past registration.
pub fn record(
    config: &Config,
    agreement: &Agreement,
    execution: &str,
    mapping: &Mapping,
    observation: &Observation,
) -> Result<()> {
    let original = Original::load(config, agreement, execution)?;
    if &original.mapping != mapping || original.receipt.is_some() {
        return Err(Unavailable);
    }
    original.check(agreement, observation)?;
    rehearsal::record(
        &config.data_dir,
        execution,
        &original.association()?,
        &mapping.embodiment,
        &observation.attempt,
        &observation.encode(agreement)?,
    )
    .map_err(unavailable)
}

/// An immutable historical read. A caller must still independently resolve
/// both current mappings, scopes, budget and time before any comparison.
pub struct Evidence {
    sample: Observation,
    mapping: Mapping,
    registration: Registration,
    bytes: Vec<u8>,
    history: Historical,
    retained: Hash,
}
impl std::fmt::Debug for Evidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Evidence").finish_non_exhaustive()
    }
}
impl Evidence {
    /// Retained host input, including the intervention and observed resource use.
    /// Verification of the signed commitment does not authenticate the host.
    pub fn observation(&self) -> &Observation {
        &self.sample
    }

    /// Original mapping, never a current owner resolution.
    pub fn mapping(&self) -> &Mapping {
        &self.mapping
    }
    /// Retained attempt, explicitly without current scope.
    pub fn attempt(&self) -> Attempt<'_> {
        Attempt {
            conditions: &self.sample.conditions,
            implementation: self.sample.implementation.clone(),
            measurement: self.sample.measurement.clone(),
            history: &self.history,
            registration: &self.registration,
            current: None,
            bytes: &self.bytes,
            retained: Some(self.retained.clone()),
        }
    }
}

// A pending read may supply a fingerprint for the write path only. It must
// never escape to a historical reader in place of the retained commitment.
fn checked(
    config: &Config,
    agreement: &Agreement,
    execution: &str,
) -> Result<(Original, Evidence, Option<Seal>)> {
    let original = Original::load(config, agreement, execution)?;
    let recorded = rehearsal::lookup(&config.data_dir, execution, &original.association()?)
        .map_err(unavailable)?
        .ok_or(Unavailable)?;
    let observed: Sample = serde_json::from_slice(&recorded.body).map_err(unavailable)?;
    let sample = observed.observation;
    if recorded.embodiment != original.mapping.embodiment
        || recorded.attempt != sample.attempt
        || sample.encode(agreement)? != recorded.body
    {
        return Err(Unavailable);
    }
    original.check(agreement, &sample)?;
    let receipt = original.receipt.as_ref().ok_or(Unavailable)?;
    let terminal = Terminal::verify(receipt, &original.trust, OffsetDateTime::now_utc())
        .map_err(unavailable)?;
    let history = checker::reopen(config, receipt).map_err(unavailable)?;
    if terminal.packet.bytes().map_err(unavailable)? != original.bytes
        || terminal.execution_id().map_err(unavailable)? != execution
        || terminal.bytes().map_err(unavailable)? != *receipt
        || history.evidence() != &Hash::from_raw_bytes(receipt)
    {
        return Err(Unavailable);
    }
    let terms = agreement.terms();
    let mapping = original.mapping.clone();
    let registration = Registration {
        scope: Scope {
            packet: mapping.packet.clone(),
            principal: terms.principal.clone(),
            familiar: mapping.embodiment.clone(),
            agreement: agreement.key().clone(),
            boundaries: terms.scope.clone(),
            criteria: terms.criteria.clone(),
            dependencies: sample.dependencies.clone(),
            target: sample.target.clone(),
            artifact: sample.artifact.clone(),
            expected: sample.expected.clone(),
            workers: terms.checker.clone(),
            max_age_seconds: terms.freshness_seconds,
        },
        execution: execution.to_owned(),
        receipt: terminal.receipt_id().map_err(unavailable)?.to_owned(),
        terminal: history.evidence().clone(),
    };
    history.assess_subject(&registration, &mapping, None, OffsetDateTime::now_utc())?;
    let bytes = original.packet.input().map_err(unavailable)?.to_vec();
    let pending = Attempt {
        conditions: &sample.conditions,
        implementation: sample.implementation.clone(),
        measurement: sample.measurement.clone(),
        history: &history,
        registration: &registration,
        current: None,
        bytes: &bytes,
        retained: None,
    };
    let retained = pending.fingerprint()?;
    if recorded
        .seal
        .as_ref()
        .is_some_and(|s| s.fingerprint != retained || s.terminal != registration.terminal)
    {
        return Err(Unavailable);
    }
    Ok((
        original,
        Evidence {
            sample,
            mapping,
            registration,
            bytes,
            history,
            retained,
        },
        recorded.seal,
    ))
}

/// Commit the complete attempt after authenticated settlement. Exact retries
/// preserve the original fingerprint and never create a new checker attempt.
pub fn seal(config: &Config, agreement: &Agreement, execution: &str) -> Result<Hash> {
    let (original, evidence, _) = checked(config, agreement, execution)?;
    let seal = Seal {
        terminal: evidence.registration.terminal,
        fingerprint: evidence.retained,
    };
    rehearsal::seal(&config.data_dir, execution, &original.association()?, &seal)
        .map_err(unavailable)?;
    Ok(seal.fingerprint)
}

/// Reverify both original ledgers and the sealed sample without creating state.
/// A previous check without this opt-in still has its ordinary checker history.
pub fn reopen(config: &Config, agreement: &Agreement, execution: &str) -> Result<Evidence> {
    let (_, mut evidence, seal) = checked(config, agreement, execution)?;
    evidence.retained = seal.ok_or(Unavailable)?.fingerprint;
    Ok(evidence)
}
