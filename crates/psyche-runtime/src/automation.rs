//! Owner-local, once-reserved SHA-256 execution and offline receipt recovery.
pub mod checker;
mod events;
mod pair;
pub mod pair_worker;
mod protected;
mod qualification_gate;
mod review;
pub mod review_worker;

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
    /// Reopen a deterministic review without authorizing, launching or retaining anything.
    ReviewInspect {
        /// Signed invocation to authenticate against the original reservation.
        packet: &'a Path,
        /// Independent execution reference from the caller.
        execution_id: &'a str,
        /// SHA-256 of the exact expected UTF-8 proposal.
        proposal_digest: &'a str,
    },
    /// Verify and retain a terminal receipt with its exact host result.
    Verify(&'a Path),
    /// Inspect a bounded event page for the existing authenticated execution.
    Events(&'a Path, &'a Path),
    /// Count entries at the host independently of results.
    HostCount,
    /// Advertise one separately enrolled pair or role-catalog profile and count observed
    /// worker entries. No profile names the original pair.
    PairHostCount(Option<&'a str>),
    /// Apply a signed opt-in protected-step request or decision.
    ProtectedStep(&'a Path),
    /// Reopen the original pending request and any consumed decision.
    ProtectedLookup(&'a Path),
    /// Fence approval issuance on a v2 pending request.
    ProtectedReserveApproval(&'a Path),
    /// Apply a signed expiry or withdrawal to the original never-approved request.
    ProtectedClose(&'a Path),
    /// Observe the protected fixture ledger.
    ProtectedCount,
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
    /// Event query shape, size or numeric bounds were invalid.
    #[error("invalid_event_request")]
    EventRequest,
    /// The requested event profile is unsupported.
    #[error("unsupported_event_profile")]
    EventProfile,
    /// Resume requires explicit replay after the cursor epoch expired.
    #[error("cursor_expired")]
    CursorExpired,
    /// The requested sequence exceeds the known committed stream.
    #[error("cursor_ahead")]
    CursorAhead,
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
    let enrolled = |key| {
        config
            .extensions
            .get::<pair::Configuration>(key)
            .map_err(|_| Error::Trust)
    };
    let role_catalog = config
        .extensions
        .get::<pair::RoleCatalogConfiguration>(pair::ROLE_CATALOG_CONFIG_KEY)
        .map_err(|_| Error::Trust)?
        .map(pair::RoleCatalogConfiguration::lanes)
        .transpose()?;
    let role_review = config
        .extensions
        .get::<review::Configuration>(review::CONFIG_KEY)
        .map_err(|_| Error::Trust)?
        .map(review::Configuration::enrolled)
        .transpose()?;
    let pairs = Pairs {
        original: enrolled(pair::CONFIG_KEY)?,
        outcome: enrolled(pair::OUTCOME_CONFIG_KEY)?,
        role_catalog,
        role_review,
    };
    dispatch(config, &trust, &pairs, op, exchange)
}

/// Owner enrollments, one per pair profile. Each profile is admitted only by its own key.
struct Pairs {
    original: Option<pair::Configuration>,
    outcome: Option<pair::Configuration>,
    role_catalog: Option<pair::RoleCatalog>,
    role_review: Option<review::Enrolled>,
}

impl Pairs {
    fn named(&self, profile: &str) -> Option<&pair::Configuration> {
        match profile {
            wire::pair::PROFILE => self.original.as_ref(),
            wire::pair::OUTCOME_PROFILE => self.outcome.as_ref(),
            _ => None,
        }
    }

    fn of(&self, packet: &Packet) -> Option<&pair::Configuration> {
        // A role-catalog packet runs only the exact enrollment its owner configured.
        if let Some(admitted) = packet.role_catalog() {
            return self
                .role_catalog
                .as_ref()
                .filter(|enrolled| enrolled.enrollment == admitted.enrollment)
                .map(|enrolled| &enrolled.lanes);
        }
        // The working roles run only under their own key, and only that exact enrollment.
        if let Some(admitted) = packet.role_review() {
            return self
                .role_review
                .as_ref()
                .filter(|enrolled| enrolled.enrollment == admitted.enrollment)
                .map(|enrolled| &enrolled.lanes);
        }
        packet
            .pair_profile()
            .and_then(|profile| self.named(profile))
    }
}

/// Bounded challenge/response transport to the live producer.
#[derive(Debug, Clone, Copy)]
pub struct LiveExchange {
    /// Carries one challenge frame and returns the producer's one signed reply, which is
    /// verified before any reservation or worker assignment.
    pub ask: fn(&Value) -> Result<Vec<u8>, Error>,
    /// Returns, without waiting, a line the producer sent unasked while a worker runs: only
    /// a signed stop of that worker is accepted (#99 row 15).
    pub listen: fn() -> Listen,
}

/// What [`LiveExchange::listen`] found.
#[derive(Debug)]
pub enum Listen {
    /// One complete line, at most 8192 bytes.
    Line(Vec<u8>),
    /// Nothing has arrived yet.
    Quiet,
    /// The producer closed its side. No stop can follow.
    Closed,
}

fn at_millis(ms: i64) -> Result<OffsetDateTime, Error> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).map_err(|_| Error::Host)
}

enum Action<'a> {
    Adopt(Option<LiveExchange>),
    Lookup,
    InspectReview,
    // The protected command already owns the directory view lock.
    ProtectedParent,
    Verify(&'a Terminal),
    Compare(&'a psyche_core::digest::Sha256Digest),
    Events(events::Query),
}

fn dispatch(
    config: &Config,
    trust: &Trust,
    pairs: &Pairs,
    op: Operation<'_>,
    exchange: Option<LiveExchange>,
) -> Result<Value, Error> {
    let dir = &config.data_dir;
    let read = |path: &Path| {
        crate::snapshot::read(path, psyche_core::contracts::MAX_DOCUMENT_BYTES as u64)
            .map_err(|_| Error::Input)
    };
    match op {
        Operation::Adopt(raw) | Operation::Lookup(raw) | Operation::Events(raw, _) => {
            let packet = Packet::verify(&read(raw)?, trust, OffsetDateTime::now_utc())?;
            let action = match op {
                Operation::Events(_, query) => {
                    if lanes(&packet) || packet.is_retention_report() {
                        return Err(Error::EventProfile);
                    }
                    let bytes = crate::snapshot::read(query, events::MAX_QUERY_BYTES)
                        .map_err(|_| Error::EventRequest)?;
                    Action::Events(events::Query::parse(&bytes)?)
                }
                Operation::Adopt(_) => Action::Adopt(exchange),
                _ => Action::Lookup,
            };
            process(dir, trust, pairs.of(&packet), &packet, action)
        }
        Operation::ReviewInspect {
            packet: raw,
            execution_id,
            proposal_digest,
        } => {
            let packet = Packet::verify(&read(raw)?, trust, OffsetDateTime::now_utc())?;
            if packet.role_review().is_none() || packet.proposal_digest()? != proposal_digest {
                return Err(wire::Error::Conflict.into());
            }
            let observed = process(
                dir,
                trust,
                pairs.of(&packet),
                &packet,
                Action::InspectReview,
            )?;
            if observed["executionId"] != execution_id {
                return Err(wire::Error::Conflict.into());
            }
            review::inspection(&packet, &observed)
        }
        Operation::Verify(raw) => {
            let terminal = Terminal::verify(&read(raw)?, trust, OffsetDateTime::now_utc())?;
            process(
                dir,
                trust,
                pairs.of(&terminal.packet),
                &terminal.packet,
                Action::Verify(&terminal),
            )
        }
        Operation::ProtectedStep(path) | Operation::ProtectedLookup(path) => protected::run(
            config,
            trust,
            &read(path)?,
            matches!(op, Operation::ProtectedLookup(_)),
        ),
        Operation::ProtectedClose(path) | Operation::ProtectedReserveApproval(path) => {
            protected::fence(
                config,
                trust,
                &read(path)?,
                matches!(op, Operation::ProtectedClose(_)),
            )
        }
        Operation::ProtectedCount => protected::count(config, trust),
        Operation::PairHostCount(Some(wire::role_catalog::PROFILE)) => {
            let enrolled = pairs.role_catalog.as_ref().ok_or(Error::Trust)?;
            let _prepared = enrolled.lanes.prepare()?;
            let counts = store::pair::counts(dir)?;
            let catalogs = wire::role_catalog::supported_catalogs();
            Ok(json!({
                "status": "observed", "profile": wire::role_catalog::PROFILE,
                "audience": wire::AUDIENCE, "freshAdmission": wire::LIVE_PROFILE,
                "workerEnrollment": enrolled.enrollment,
                "workerAdmission": wire::WORKER_PROFILE,
                "supportedCatalogs": catalogs,
                "counts": counts
            }))
        }
        Operation::PairHostCount(Some(wire::role_review::PROFILE)) => {
            let enrolled = pairs.role_review.as_ref().ok_or(Error::Trust)?;
            let _prepared = enrolled.lanes.prepare()?;
            // Physical entries of each lane, in implementer and reviewer order.
            let counts = [
                store::lane::entries(dir, wire::role_review::IMPLEMENTER)?,
                store::lane::entries(dir, wire::role_review::REVIEWER)?,
            ];
            let catalogs = wire::role_review::supported_catalogs();
            Ok(json!({
                "status": "observed", "profile": wire::role_review::PROFILE,
                "audience": wire::AUDIENCE, "freshAdmission": wire::LIVE_PROFILE,
                "workerEnrollment": enrolled.enrollment,
                "workerAdmission": wire::WORKER_PROFILE,
                "supportedCatalogs": catalogs,
                "counts": counts
            }))
        }
        Operation::PairHostCount(profile) => {
            let profile = match profile.unwrap_or(wire::pair::PROFILE) {
                wire::pair::PROFILE => wire::pair::PROFILE,
                wire::pair::OUTCOME_PROFILE => wire::pair::OUTCOME_PROFILE,
                _ => return Err(Error::Trust),
            };
            let config = pairs.named(profile).ok_or(Error::Trust)?;
            let _prepared = config.prepare()?;
            let counts = store::pair::counts(dir)?;
            Ok(json!({
                "status": "observed", "profile": profile, "audience": wire::AUDIENCE,
                "freshAdmission": wire::LIVE_PROFILE,
                "workerEnrollment": config.enrollment,
                "workerAdmission": wire::WORKER_PROFILE,
                "counts": counts
            }))
        }
        Operation::HostCount => {
            let mut descriptors = vec!["sha256-text.1"];
            if trust.allow_retention_report && trust.allow_fresh {
                descriptors.push("retention-report.1");
            }
            Ok(
                json!({"status":"observed","profile":wire::PROFILE,"audience":wire::AUDIENCE,"freshAdmission":wire::LIVE_PROFILE,"eventProfile":events::PAGE,"operationDescriptors":descriptors,"count":store::host_count(dir)?}),
            )
        }
    }
}

fn process(
    dir: &Path,
    trust: &Trust,
    configuration: Option<&pair::Configuration>,
    packet: &Packet,
    action: Action<'_>,
) -> Result<Value, Error> {
    let terminal = match &action {
        Action::Verify(t) => Some(*t),
        _ => None,
    };
    let event_page = |query: &events::Query, id: &str, high| {
        let day = OffsetDateTime::now_utc().unix_timestamp().div_euclid(86400);
        query.page(
            packet,
            id,
            high,
            u64::try_from(day).map_err(|_| Error::Host)?,
        )
    };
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
    let mut installation = None;
    // Only the process that negotiated the fresh reservation can ask for worker admissions.
    let mut live = None;
    let reservation = match store::lookup(dir, &assoc)? {
        Some(existing) => existing,
        None if !matches!(action, Action::Adopt(_)) => return Err(Error::Missing),
        None if !trust.allow_fresh
            || (packet.is_retention_report() && !trust.allow_retention_report) =>
        {
            return Err(Error::Disabled);
        }
        None if !packet.fresh(OffsetDateTime::now_utc()) => return Err(wire::Error::Expired.into()),
        None => {
            if let Some(workers) = packet.workers() {
                let configuration = configuration.ok_or(Error::Trust)?;
                if &configuration.enrollment != workers {
                    return Err(Error::Trust);
                }
                installation = Some(configuration.prepare()?);
            } else if admitted(packet).is_some() {
                // `Pairs::of` already matched the owner's enrollment to the signed one.
                installation = Some(configuration.ok_or(Error::Trust)?.prepare()?);
            }
            let Action::Adopt(Some(exchange)) = action else {
                return Err(Error::Live);
            };
            if let Some(configuration) = configuration {
                configuration
                    .checkpoint(qualification_gate::BEFORE_HOST_CHALLENGE)
                    .map_err(|_| Error::Host)?;
            }
            let challenge = Challenge::new()?;
            let raw = (exchange.ask)(&challenge.frame())?;
            let permit = challenge.answer(packet, &raw, OffsetDateTime::now_utc())?;
            live = Some(exchange);
            store::reserve(dir, &assoc, permit.bytes(), |ms| {
                at_millis(ms).is_ok_and(|at| permit.fresh(packet, at))
            })?
        }
    };
    packet.check_original_pin(&reservation.original_pin)?;
    // The reservation permit admits the execution. For a pair it admits no lane: each
    // worker assignment below needs its own admission from the live producer.
    let permit = Permit::verify(
        packet,
        &reservation.permit,
        at_millis(reservation.admitted_ms)?,
    )?;
    // A role-catalog execution runs only under its original binding. The first admission
    // commits it before either lane enters; every later read requires that same binding and
    // never recreates a lost one.
    let bound = match admitted(packet) {
        Some(admitted) if reservation.first => Some(
            store::role::bind(
                dir,
                &reservation.execution,
                &admitted.assignments,
                &admitted.catalog,
            )?
            .binding,
        ),
        Some(_) => store::role::lookup(dir, &reservation.execution)?,
        None => None,
    };
    if let (Some(admitted), Some(binding)) = (admitted(packet), &bound)
        && binding.digest != admitted.admitted_digest()?
    {
        return Err(store::Error::Conflict.into());
    }
    if lanes(packet) && reservation.first {
        // Refuse a damaged adjunct before either worker enters. Worker execution itself
        // must not hold the shared view or block unrelated protected admissions.
        if packet.workers().is_some() {
            let _view = protected::view_lock(dir, false)?;
            store::protected::bound_lookup(
                dir,
                &reservation.execution,
                reservation.continuation.as_ref(),
            )?;
        }
        // A withheld, unanswered or unverifiable admission leaves that lane unentered and
        // the execution indeterminate. Nothing here retries it.
        let installation = installation.as_ref().ok_or(Error::Trust)?;
        let launch = if packet.role_review().is_some() {
            review::launch
        } else {
            pair::launch
        };
        let launched = live.ok_or(Error::Live).and_then(|exchange| {
            launch(
                dir,
                &reservation.execution,
                &assoc,
                packet,
                installation,
                exchange,
            )
        });
        if launched.is_err() {
            return Ok(uncertain(&reservation));
        }
    }
    let view = if packet.workers().is_some() && !matches!(action, Action::ProtectedParent) {
        Some(protected::view_lock(dir, false)?)
    } else {
        None
    };
    // Reservation creates the directory on first admission. Refresh the mutable receipt
    // and commitment under the same lock used to read and authenticate the adjunct.
    let reservation = if view.is_some() {
        store::lookup(dir, &assoc)?.ok_or(Error::Missing)?
    } else {
        reservation
    };
    let id = &reservation.execution;
    let protected_record = if packet.workers().is_some() {
        store::protected::bound_lookup(dir, id, reservation.continuation.as_ref())?
    } else {
        if reservation.continuation.is_some() {
            return Err(store::Error::Storage.into());
        }
        None
    };
    let observed = if lanes(packet) {
        let observed = if packet.role_review().is_some() {
            match review::result(dir, id, &assoc, packet)? {
                review::Observation::Reviewed(result) => Some(result),
                review::Observation::Proposal(frame) if matches!(action, Action::InspectReview) => {
                    if bound.is_none() || reservation.receipt.is_some() {
                        return Err(Error::Host);
                    }
                    packet.check_proposal(id, &frame)?;
                    let mut partial = uncertain(&reservation);
                    partial["proposal"] = frame;
                    return Ok(partial);
                }
                _ => None,
            }
        } else {
            pair::result(dir, id, &assoc, packet)?
        };
        // Lane evidence without the binding it ran under is not a result.
        if admitted(packet).is_some() && observed.is_some() && bound.is_none() {
            return Err(store::Error::Storage.into());
        }
        observed
    } else {
        if reservation.first && run_host(dir, id, packet, &assoc, &permit).is_err() {
            return Ok(uncertain(&reservation));
        }
        match store::host_result(dir, id, &assoc) {
            Ok(raw) => raw
                .map(|raw| strict_json(&raw).map_err(|_| Error::Host))
                .transpose()?,
            Err(store::Error::Storage) if !matches!(action, Action::Events(_)) => {
                return Ok(uncertain(&reservation));
            }
            Err(e) => return Err(e.into()),
        }
    };
    let Some(result) = observed else {
        return match &action {
            Action::Events(_) if reservation.receipt.is_some() => Err(Error::Host),
            Action::Events(query) => event_page(query, id, events::Committed::Reservation),
            // A worker terminated under a verified producer stop is reported from its
            // committed row on every read. It is never a result and never a receipt.
            _ if lanes(packet) && packet.role_review().is_none() => {
                Ok(pair::terminated(dir, id, &assoc, packet)?
                    .unwrap_or_else(|| uncertain(&reservation)))
            }
            _ => Ok(uncertain(&reservation)),
        };
    };
    packet.check_result(id, &result)?;
    let mut report = json!({"status":"result_available","executionId":id,"result":result,"pinDigest":packet.pin_digest()?});
    let protected_time =
        if let (Some(c), Some(record)) = (&reservation.continuation, &protected_record) {
            report["protectedStepDigest"] = json!(c.pending);
            protected::recover(dir, trust, packet, id, &result, record)?
        } else {
            None
        };
    let closure_digest = protected_record
        .as_ref()
        .and_then(|r| r.closed.as_deref())
        .map(psyche_core::digest::Sha256Digest::from_raw_bytes);
    if let Some(digest) = &closure_digest {
        report["closureDigest"] = json!(digest);
    }
    // A retained verdict is never cached as a boolean. Revalidate the full signed terminal packet.
    let original = reservation
        .receipt
        .as_deref()
        .map(|raw| Terminal::verify(raw, trust, OffsetDateTime::now_utc()))
        .transpose()?;

    if let Action::Compare(expected) = &action {
        let retained = original.as_ref().ok_or(Error::Missing)?;
        if &psyche_core::digest::Sha256Digest::from_raw_bytes(&retained.bytes()?) != *expected {
            return Err(wire::Error::Conflict.into());
        }
    }
    for verified in original.iter().chain(terminal) {
        if verified.packet.bytes()? != bytes
            || verified.closure_digest() != closure_digest.as_ref().map(|d| d.as_str())
        {
            return Err(wire::Error::Conflict.into());
        }
        verified.after_admission(at_millis(reservation.admitted_ms)?)?;
        verified.check_host(&result)?;
        if protected_record.is_some() {
            verified.after_admission(protected_time.ok_or(wire::Error::Conflict)?)?;
        }
        report["status"] = json!("verified");
        report["receiptId"] = json!(verified.receipt_id()?);
    }
    if let Action::Events(query) = &action {
        return event_page(
            query,
            id,
            if original.is_some() {
                events::Committed::VerifiedReceipt
            } else {
                events::Committed::HostResult
            },
        );
    }
    if let Some(verified) = terminal {
        let bytes = verified.bytes()?;
        if packet.workers().is_some() {
            store::retain_with_continuation(dir, &assoc, id, &bytes, protected_record.as_ref())?;
        } else {
            store::retain(dir, &assoc, id, &bytes)?;
        }
    }
    Ok(report)
}

/// Whether the packet runs two enrolled lanes: a two-lane pair or either role-catalog pair.
fn lanes(packet: &Packet) -> bool {
    packet.workers().is_some() || admitted(packet).is_some()
}

/// The admitted set of either role-catalog profile. Both bind it in the role host store.
fn admitted(packet: &Packet) -> Option<&wire::role_catalog::Admitted> {
    packet.role_catalog().or_else(|| packet.role_review())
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
