//! Read-only evidence for the signed v2 digest check.
//!
//! Only the terminal bytes are an observation. The owner must independently load
//! the pre-dispatch registration and the current snapshot from trusted state.
//! Never deserialize either from a worker response or treat a finding as a grant.
use super::{Action, Config, Error, Terminal, Trust, process, wire};
use psyche_core::digest::{Sha256Digest, digest};
use time::OffsetDateTime;

/// Immutable owner commitments. Each digest covers the complete named value
/// including its namespace, stable identity and applicable revision.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Scope {
    /// Current attempt selected by the owner, pinned by canonical signed packet.
    /// A newer attempt supersedes this one even under otherwise identical terms.
    pub packet: Sha256Digest,
    /// Accountable principal and authorization audience.
    pub principal: Sha256Digest,
    /// Familiar snapshot including applicable restrictions.
    pub familiar: Sha256Digest,
    /// Accepted intent or commitment and revision.
    pub agreement: Sha256Digest,
    /// Accepted observation scope and revision.
    pub boundaries: Sha256Digest,
    /// Accepted criteria and revision.
    pub criteria: Sha256Digest,
    /// Canonically ordered vector of source identities and revisions.
    pub dependencies: Sha256Digest,
    /// Target identity and revision.
    pub target: Sha256Digest,
    /// Exact input bytes at that target.
    pub artifact: Sha256Digest,
    /// Expected bytes under the accepted criterion.
    pub expected: Sha256Digest,
    /// Canonical signed worker enrollment including both executable digests.
    pub workers: Sha256Digest,
    /// Maximum age from signed decision, conservatively preceding worker entry.
    pub max_age_seconds: std::num::NonZeroU32,
}

/// Trusted producer correlation. Bind scope to the packet before dispatch.
/// Join execution and terminal only from that reservation's authoritative settlement.
pub struct Registration {
    /// Scope in force at admission.
    pub scope: Scope,
    /// Execution assigned to that reservation.
    pub execution: String,
    /// Receipt identifier from producer settlement.
    pub receipt: String,
    /// SHA-256 of the complete canonical terminal evidence.
    pub terminal: Sha256Digest,
}

/// Reopened evidence. This remains historical even after a dependency changes.
pub struct Historical {
    pub(crate) identity: wire::DispatchIdentity,
    packet: Sha256Digest,
    receipt: String,
    execution: String,
    artifact: Sha256Digest,
    expected: Sha256Digest,
    workers: Sha256Digest,
    principal: Sha256Digest,
    familiar: Sha256Digest,
    interval: (OffsetDateTime, OffsetDateTime),
    result: Sha256Digest,
}

/// Assessment of the checked bytes only. No variant authorizes work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// The checked artifact matched the accepted digest.
    Match,
    /// Logical remediation key, stable across redelivery of the same evidence.
    Mismatch(Sha256Digest),
    /// The registered attempt or current scope does not match.
    Inapplicable,
    /// The observation window has closed or trusted time precedes settlement.
    OutsideWindow,
}

/// Authenticated finding bound to the exact owner registration and current scope.
/// Fields stay private so another crate cannot manufacture an accepted assessment.
pub struct Assessment {
    pub(crate) subject: Option<Sha256Digest>,
    interval: (OffsetDateTime, OffsetDateTime),
    execution: String,
    receipt: String,
    finding: Finding,
    evidence: Sha256Digest,
    registered: Scope,
    current: Option<Scope>,
}

/// Authenticate the terminal and independently reopen the original host records.
/// Never adopts, launches, accepts a new receipt or updates a registration.
pub fn reopen(config: &Config, bytes: &[u8]) -> Result<Historical, Error> {
    let trust: Trust = config
        .extensions
        .get(wire::AUDIENCE)
        .map_err(|_| Error::Trust)?
        .ok_or(Error::Trust)?;
    let terminal = Terminal::verify(bytes, &trust, OffsetDateTime::now_utc())?;
    if terminal.packet.expected_digest().is_none() {
        return Err(wire::Error::Conflict.into());
    }
    let result = Sha256Digest::from_raw_bytes(&terminal.bytes()?);
    let report = process(
        &config.data_dir,
        &trust,
        None,
        &terminal.packet,
        Action::Compare(&result),
    )?;
    if report["status"] != "verified" {
        return Err(Error::Missing);
    }
    let packet = &terminal.packet;
    let (principal, familiar) = terminal.subject()?;
    Ok(Historical {
        identity: terminal.dispatch_identity()?,
        packet: Sha256Digest::from_raw_bytes(&packet.bytes()?),
        receipt: terminal.receipt_id()?.to_owned(),
        execution: terminal.execution_id()?.to_owned(),
        artifact: Sha256Digest::from_raw_bytes(packet.input()?),
        expected: Sha256Digest::parse(packet.expected_digest().ok_or(Error::Host)?)
            .map_err(|_| Error::Host)?,
        workers: digest(packet.workers().ok_or(Error::Host)?).map_err(|_| Error::Host)?,
        principal,
        familiar,
        interval: terminal.observation_interval()?,
        result,
    })
}

impl std::fmt::Debug for Historical {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Historical").finish_non_exhaustive()
    }
}

impl Historical {
    /// Immutable evidence reference for historical inspection.
    pub fn evidence(&self) -> &Sha256Digest {
        &self.result
    }

    /// Compare against independently obtained owner state at trusted time.
    /// A missing current snapshot, withdrawn observation authority or ineligible
    /// worker must yield no current scope. Fresh dispatch is a separate decision.
    pub fn assess(
        &self,
        registered: &Registration,
        current: Option<&Scope>,
        now: OffsetDateTime,
    ) -> Result<Finding, Error> {
        self.finding(registered, current, now)
    }

    /// Return a non-forgeable assessment for another in-crate owner projection.
    /// This adds no authority and retains the exact scope inputs used for the finding.
    pub fn assess_bound(
        &self,
        registered: &Registration,
        current: Option<&Scope>,
        now: OffsetDateTime,
    ) -> Result<Assessment, Error> {
        Ok(Assessment {
            subject: None,
            interval: self.interval,
            execution: self.execution.clone(),
            receipt: self.receipt.clone(),
            finding: self.finding(registered, current, now)?,
            evidence: self.result.clone(),
            registered: registered.scope.clone(),
            current: current.cloned(),
        })
    }

    fn finding(
        &self,
        registered: &Registration,
        current: Option<&Scope>,
        now: OffsetDateTime,
    ) -> Result<Finding, Error> {
        let scope = &registered.scope;
        if current != Some(scope)
            || self.result != registered.terminal
            || self.receipt != registered.receipt
            || self.execution != registered.execution
            || self.packet != scope.packet
            || self.artifact != scope.artifact
            || self.expected != scope.expected
            || self.workers != scope.workers
            || self.principal != scope.principal
            || self.familiar != scope.familiar
        {
            return Ok(Finding::Inapplicable);
        }
        let (start, end) = self.interval;
        if now < end
            || now - start >= time::Duration::seconds(i64::from(scope.max_age_seconds.get()))
        {
            return Ok(Finding::OutsideWindow);
        }
        if self.expected == self.artifact {
            return Ok(Finding::Match);
        }
        let key = digest(&("psyche.digest-regression.v1", scope, &self.result))
            .map_err(|_| Error::Host)?;
        Ok(Finding::Mismatch(key))
    }
}

impl Assessment {
    /// Signed decision and settlement bound the observation. A tie cannot prove order.
    pub(crate) fn follows(&self, prior: &Self) -> bool {
        self.interval.0 > prior.interval.1
            && self.execution != prior.execution
            && self.receipt != prior.receipt
            && self.registered.packet != prior.registered.packet
            && self.evidence != prior.evidence
    }

    /// Checked terminal evidence commitment.
    pub fn evidence(&self) -> &Sha256Digest {
        &self.evidence
    }

    pub(crate) fn finding(&self) -> &Finding {
        &self.finding
    }

    pub(crate) fn registered(&self) -> &Scope {
        &self.registered
    }

    pub(crate) fn current(&self) -> Option<&Scope> {
        self.current.as_ref()
    }
}

impl std::fmt::Debug for Assessment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assessment").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registration").finish_non_exhaustive()
    }
}
