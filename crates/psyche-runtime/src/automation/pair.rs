//! Installed opt-in pair with worker process evidence separate from receipt storage.
use super::pair_worker::{self as io_wire, Entry, Input, Outcome, Output, Role};
use super::{
    Association, Error, Listen, LiveExchange, Packet, canonical_bytes, qualification_gate,
};
use psyche_core::digest::digest;
use psyche_coven::automation::{
    Assignment, Challenge, WorkerPermit, WorkerStop, pair::Workers, role_catalog,
};
use psyche_store::automation::pair::{self as db, Worker};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use time::OffsetDateTime;

pub(super) const CONFIG_KEY: &str = "psyche.automation.two-lane.v1";
/// Separate owner enrollment for the outcome profile. Enrolling the original profile
/// never admits this one.
pub(super) const OUTCOME_CONFIG_KEY: &str = "psyche.automation.two-lane.v2";
/// Separate owner enrollment for `coven.psyche.role-catalog.v1` (#127, M4b-2). Enrolling
/// either pair profile never admits this one, and this key admits neither of them.
pub(super) const ROLE_CATALOG_CONFIG_KEY: &str = "psyche.automation.role-catalog.v1";
const SANDBOX: &str = r#"(version 1)
(deny default)
(import "dyld-support.sb")
(allow syscall*)
(allow sysctl-read)
(allow file-map-executable (literal (param "WORKER")) (subpath "/usr/lib"))
(deny network*)
(deny file-write*)
(allow process-exec (literal (param "WORKER")))
(allow file-read* (literal (param "WORKER")))"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Configuration {
    pub(super) enrollment: Workers,
    digest_executable: PathBuf,
    verifier_executable: PathBuf,
    #[serde(default)]
    qualification_gate: Option<qualification_gate::Gate>,
}

/// The owner's role-catalog enrollment: the exact enrollment the producer must sign, and
/// the executables of catalog v1's digest and verifier lanes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RoleCatalogConfiguration {
    enrollment: Value,
    digest_executable: PathBuf,
    verifier_executable: PathBuf,
    #[serde(default)]
    qualification_gate: Option<qualification_gate::Gate>,
}

/// An owner role-catalog enrollment, ready for the two-lane executor.
pub(super) struct RoleCatalog {
    /// The enrollment a packet must carry, compared exactly.
    pub(super) enrollment: Value,
    /// Catalog v1's two lanes as the pair executor runs them.
    pub(super) lanes: Configuration,
}

impl RoleCatalogConfiguration {
    /// Maps the enrollment onto catalog v1's two lanes. An enrollment for another
    /// catalog, or without exactly one digest and one verifier worker, enrolls nothing.
    pub(super) fn lanes(self) -> Result<RoleCatalog, Error> {
        let catalog = self.enrollment["catalogDigest"].as_str();
        let supported = role_catalog::supported_catalogs();
        if !supported.iter().any(|pin| Some(pin.as_str()) == catalog) {
            return Err(Error::Trust);
        }
        // Exactly two workers, one per lane, so each role names exactly one worker.
        let workers = self.enrollment["workers"].as_array().ok_or(Error::Trust)?;
        if workers.len() != 2 {
            return Err(Error::Trust);
        }
        let lane = |role: &str| {
            workers
                .iter()
                .find(|worker| worker["role"] == role)
                .map(|w| json!({"id": w["id"], "executableDigest": w["executableDigest"]}))
                .ok_or(Error::Trust)
        };
        let enrollment: Workers = serde_json::from_value(json!({
            "digest": lane("digest")?,
            "verifier": lane("verifier")?
        }))
        .map_err(|_| Error::Trust)?;
        enrollment.validate()?;
        Ok(RoleCatalog {
            enrollment: self.enrollment,
            lanes: Configuration {
                enrollment,
                digest_executable: self.digest_executable,
                verifier_executable: self.verifier_executable,
                qualification_gate: self.qualification_gate,
            },
        })
    }
}

pub(super) struct Installation {
    _snapshot: tempfile::TempDir,
    digest: PathBuf,
    verifier: PathBuf,
    qualification_gate: Option<qualification_gate::Gate>,
}

impl Installation {
    /// The installed executables in lane order.
    pub(super) fn executables(&self) -> [&Path; 2] {
        [&self.digest, &self.verifier]
    }
}

impl Configuration {
    /// Two enrolled lanes in execution order, for a profile that names them itself.
    pub(super) fn ordered(enrollment: Workers, first: PathBuf, second: PathBuf) -> Self {
        Self {
            enrollment,
            digest_executable: first,
            verifier_executable: second,
            qualification_gate: None,
        }
    }

    pub(super) fn checkpoint(&self, point: &str) -> std::io::Result<()> {
        match &self.qualification_gate {
            Some(gate) => gate.checkpoint(point),
            None => Ok(()),
        }
    }

    pub(super) fn prepare(&self) -> Result<Installation, Error> {
        if !cfg!(target_os = "macos") {
            return Err(Error::Platform);
        }
        self.enrollment.validate()?;
        if !self.digest_executable.is_absolute() || !self.verifier_executable.is_absolute() {
            return Err(Error::Trust);
        }
        let snapshot = tempfile::tempdir().map_err(|_| Error::Host)?;
        let directory = snapshot.path().canonicalize().map_err(|_| Error::Host)?;
        let digest = directory.join("digest");
        let verifier = directory.join("verifier");
        for (input, installed, expected) in [
            (
                &self.digest_executable,
                &digest,
                &self.enrollment.digest.executable_digest,
            ),
            (
                &self.verifier_executable,
                &verifier,
                &self.enrollment.verifier.executable_digest,
            ),
        ] {
            let bytes = crate::snapshot::read(input, 32 * 1024 * 1024).map_err(|_| Error::Trust)?;
            if format!("sha256:{:x}", Sha256::digest(&bytes)) != *expected {
                return Err(Error::Trust);
            }
            fs::write(installed, bytes).map_err(|_| Error::Host)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(installed, fs::Permissions::from_mode(0o500))
                    .map_err(|_| Error::Host)?;
            }
        }
        Ok(Installation {
            _snapshot: snapshot,
            digest,
            verifier,
            qualification_gate: self.qualification_gate.clone(),
        })
    }
}

enum Frame {
    Entry(Value),
    Terminal(Value),
    Eof,
}

/// How one worker conversation ended.
enum Conversation<T> {
    /// The worker sent its terminal frame and exited cleanly.
    Completed(T, Value),
    /// A verified producer stop arrived first. The worker was killed and reaped; the bytes are
    /// the canonical exit observation.
    Terminated(T, Vec<u8>),
}

/// Polls the live producer while a worker runs. `Ok(Some(stop))` is a verified stop for this
/// worker; any other line is an error that leaves the worker indeterminate.
type Watch<'a> = &'a mut dyn FnMut() -> Result<Option<Vec<u8>>, Error>;

/// Runs one installed worker in its sandbox, from its entry frame to a clean exit.
///
/// `entered` receives the entry frame and this launch's challenge. It must verify the
/// frame and commit it before it returns: only then does the worker receive `input`. The
/// terminal frame comes back unverified, so the caller recomputes it before retaining it.
pub(super) fn converse<T>(
    binary: &Path,
    input: &impl serde::Serialize,
    entered: impl FnOnce(Value, &str) -> Result<T, Error>,
    fresh: impl FnOnce() -> bool,
) -> Result<(T, Value), Error> {
    match conduct(binary, input, entered, fresh, None)? {
        Conversation::Completed(state, terminal) => Ok((state, terminal)),
        Conversation::Terminated(..) => Err(Error::Host),
    }
}

/// [`converse`], also listening for a producer stop while the entered worker runs (#99 row
/// 15). Once the terminal frame has been read the worker's result wins and nothing else is
/// read from the producer.
fn conduct<T>(
    binary: &Path,
    input: &impl serde::Serialize,
    entered: impl FnOnce(Value, &str) -> Result<T, Error>,
    fresh: impl FnOnce() -> bool,
    mut watch: Option<Watch<'_>>,
) -> Result<Conversation<T>, Error> {
    let challenge = Challenge::new()?;
    let challenge = &challenge.nonce()[..32];
    let mut argument = std::ffi::OsString::from("WORKER=");
    argument.push(binary);
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut child = Command::new("/usr/bin/sandbox-exec")
        .env_clear()
        .current_dir("/")
        .arg("-D")
        .arg(argument)
        .arg("-p")
        .arg(SANDBOX)
        .arg(binary)
        .arg(challenge)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Host)?;

    let attempt = (|| {
        let stdout = child.stdout.take().ok_or(Error::Host)?;
        let stdin = child.stdin.take().ok_or(Error::Host)?;
        let (send, receive) = mpsc::sync_channel(3);
        thread::spawn(move || {
            let mut stream = BufReader::new(stdout);
            let Ok(entry) = io_wire::read_frame(&mut stream) else {
                return;
            };
            if send.send(Frame::Entry(entry)).is_err() {
                return;
            }
            let Ok(terminal) = io_wire::read_frame(&mut stream) else {
                return;
            };
            if send.send(Frame::Terminal(terminal)).is_err() {
                return;
            }
            if stream.fill_buf().is_ok_and(<[u8]>::is_empty) {
                let _ = send.send(Frame::Eof);
            }
        });
        let read = || {
            receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| Error::Host)
        };
        let Frame::Entry(entry) = read()? else {
            return Err(Error::Host);
        };
        let state = entered(entry, challenge)?;
        if !fresh() {
            return Err(Error::Disabled);
        }
        // A stop may arrive while entry is being committed. Observe it before the
        // worker receives input so this boundary cannot start an avoidable effect.
        if let Some(watch) = watch.as_mut()
            && let Some(stop) = watch()?
        {
            return stop_worker(&mut child, state, &stop);
        }
        let mut bytes = Vec::new();
        io_wire::write_frame(&mut bytes, input).map_err(|_| Error::Host)?;
        thread::spawn(move || {
            use std::io::Write;
            let _ = {
                let mut stdin = stdin;
                stdin.write_all(&bytes)
            };
        });
        let terminal = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = match watch {
                Some(_) => remaining.min(Duration::from_millis(25)),
                None => remaining,
            };
            match receive.recv_timeout(wait) {
                Ok(Frame::Terminal(terminal)) => break terminal,
                Ok(_) => return Err(Error::Host),
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {
                    let Some(watch) = watch.as_mut() else {
                        continue;
                    };
                    let Some(stop) = watch()? else {
                        continue;
                    };
                    return stop_worker(&mut child, state, &stop);
                }
                Err(_) => return Err(Error::Host),
            }
        };
        if !matches!(read()?, Frame::Eof) {
            return Err(Error::Host);
        }
        loop {
            if let Some(status) = child.try_wait().map_err(|_| Error::Host)? {
                if !status.success() {
                    return Err(Error::Host);
                }
                break;
            }
            if Instant::now() >= deadline {
                return Err(Error::Host);
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(Conversation::Completed(state, terminal))
    })();
    if attempt.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    attempt
}

fn stop_worker<T>(
    child: &mut std::process::Child,
    state: T,
    stop: &[u8],
) -> Result<Conversation<T>, Error> {
    child.kill().map_err(|_| Error::Host)?;
    let status = child.wait().map_err(|_| Error::Host)?;
    // A clean exit may have won before the kill reached the worker. Its effect is
    // unknown without the terminal frame, so it cannot become a stopped worker.
    if signal(status) != Some(9) {
        return Err(Error::Host);
    }
    let observation = canonical_bytes(&json!({
        "stopDigest": psyche_core::digest::Sha256Digest::from_raw_bytes(stop).as_str(),
        "exitCode": status.code(),
        "signal": signal(status),
    }))
    .map_err(|_| Error::Host)?;
    Ok(Conversation::Terminated(state, observation))
}

/// The live producer and the admitted worker it may stop.
struct Stop<'a> {
    exchange: LiveExchange,
    packet: &'a Packet,
    nonce: String,
    assignment: Assignment<'a>,
}

/// Runs one admitted worker. `None` means a verified producer stop terminated it and the
/// termination was committed in place of a result.
fn run_worker(
    binary: &Path,
    role: Role,
    input: &Input,
    claim: db::Claim,
    fresh: impl FnOnce() -> bool,
    stop: &Stop<'_>,
    gate: Option<&qualification_gate::Gate>,
) -> Result<Option<Value>, Error> {
    let mut listen = || match (stop.exchange.listen)() {
        Listen::Quiet | Listen::Closed => Ok(None),
        Listen::Line(raw) => WorkerStop::verify(
            stop.packet,
            &raw,
            &stop.nonce,
            &stop.assignment,
            OffsetDateTime::now_utc(),
        )
        .map(|verified| Some(verified.bytes().to_vec()))
        .map_err(|_| Error::Host),
    };
    let conversation = conduct(
        binary,
        input,
        |frame, challenge| {
            let entry: Entry = serde_json::from_value(frame).map_err(|_| Error::Host)?;
            if !entry.matches(role, challenge) {
                return Err(Error::Host);
            }
            let entry_bytes = canonical_bytes(&entry).map_err(|_| Error::Host)?;
            let entered = claim.observe_entry(&entry_bytes)?;
            if let Some(gate) = gate {
                gate.checkpoint(match role {
                    Role::Digest => qualification_gate::DIGEST_ENTERED,
                    Role::Verifier => qualification_gate::VERIFIER_ENTERED,
                })
                .map_err(|_| Error::Host)?;
            }
            Ok((entered, entry))
        },
        fresh,
        Some(&mut listen),
    )?;
    let ((entered, entry), terminal) = match conversation {
        Conversation::Completed(state, terminal) => (state, terminal),
        Conversation::Terminated((entered, _), observation) => {
            let at = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
            let at = i64::try_from(at).map_err(|_| Error::Host)?;
            entered.terminate(&input.assignment_digest, &observation, at)?;
            return Ok(None);
        }
    };
    // Either protocol retains only the frame the runtime recomputed from the signed
    // input. A reported failure the input does not imply is an incomplete observation.
    let mut result = if input.outcome_profile.is_some() {
        let outcome: Outcome = serde_json::from_value(terminal).map_err(|_| Error::Host)?;
        io_wire::validate_outcome(role, input, &outcome).map_err(|_| Error::Host)?;
        serde_json::to_value(outcome)
    } else {
        let output: Output = serde_json::from_value(terminal).map_err(|_| Error::Host)?;
        io_wire::validate(role, input, &output).map_err(|_| Error::Host)?;
        serde_json::to_value(output)
    }
    .map_err(|_| Error::Host)?;
    result["entryDigest"] = json!(digest(&entry).map_err(|_| Error::Host)?);
    let bytes = canonical_bytes(&result).map_err(|_| Error::Host)?;
    if role == Role::Verifier
        && let Some(gate) = gate
    {
        gate.checkpoint(qualification_gate::BEFORE_VERIFIER_RESULT)
            .map_err(|_| Error::Host)?;
    }
    entered.retain(&bytes)?;
    Ok(Some(result))
}

fn worker(role: Role, enrollment: &[u8]) -> Worker<'_> {
    Worker {
        role: match role {
            Role::Digest => db::Role::Digest,
            Role::Verifier => db::Role::Verifier,
        },
        enrollment,
    }
}

fn enrollments(packet: &Packet) -> Result<[Vec<u8>; 2], Error> {
    // A role-catalog lane is keyed by its signed role-catalog descriptor entry.
    if let Some(admitted) = packet.role_catalog() {
        let lane = |role| {
            canonical_bytes(admitted.lane(role).ok_or(Error::Trust)?).map_err(|_| Error::Host)
        };
        return Ok([lane("digest")?, lane("verifier")?]);
    }
    let descriptor = packet.workers().ok_or(Error::Trust)?.descriptor();
    Ok([
        canonical_bytes(&descriptor["workers"][0]).map_err(|_| Error::Host)?,
        canonical_bytes(&descriptor["workers"][1]).map_err(|_| Error::Host)?,
    ])
}

/// Asks the live producer to admit one worker assignment and verifies its signed reply.
/// The producer serializes this decision with an owner stop, so a stop that commits first
/// withholds the reply and the worker is never reserved or entered.
pub(super) fn admit(
    exchange: LiveExchange,
    packet: &Packet,
    assignment: &Assignment<'_>,
) -> Result<WorkerPermit, Error> {
    admit_live(exchange, packet, assignment).map(|(permit, _)| permit)
}

/// [`admit`], also returning the admission challenge nonce a later stop of this worker names.
fn admit_live(
    exchange: LiveExchange,
    packet: &Packet,
    assignment: &Assignment<'_>,
) -> Result<(WorkerPermit, String), Error> {
    let challenge = Challenge::new()?;
    let nonce = challenge.nonce().to_owned();
    let raw = (exchange.ask)(&challenge.worker_frame(assignment))?;
    let permit = challenge.answer_worker(packet, &raw, assignment, OffsetDateTime::now_utc())?;
    Ok((permit, nonce))
}

pub(super) fn launch(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    packet: &Packet,
    installation: &Installation,
    exchange: LiveExchange,
) -> Result<(), Error> {
    let [digest_worker, verifier_worker] = enrollments(packet)?;
    let text = std::str::from_utf8(packet.input()?).map_err(|_| Error::Host)?;
    let outcome_profile = packet
        .expected_digest()
        .map(|_| io_wire::OUTCOME_PROFILE.to_owned());
    let digest_input = Input {
        assignment_digest: packet.assignment_digest(execution, false, None)?,
        text: text.to_owned(),
        predecessor_digest: None,
        outcome_profile: outcome_profile.clone(),
        expected_digest: None,
    };
    let assignment = Assignment {
        execution,
        role: "digest",
        digest: &digest_input.assignment_digest,
        dependency: None,
    };
    let (admission, nonce) = admit_live(exchange, packet, &assignment)?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        worker(Role::Digest, &digest_worker),
        None,
        fresh,
    )?;
    let stop = Stop {
        exchange,
        packet,
        nonce,
        assignment,
    };
    // A terminated first lane ends the execution: the verifier is never admitted.
    let Some(first) = run_worker(
        &installation.digest,
        Role::Digest,
        &digest_input,
        claim,
        fresh,
        &stop,
        installation.qualification_gate.as_ref(),
    )?
    else {
        return Ok(());
    };
    let first_bytes = canonical_bytes(&first).map_err(|_| Error::Host)?;
    let first_digest = digest(&first).map_err(|_| Error::Host)?.to_string();
    let verifier_input = Input {
        assignment_digest: packet.assignment_digest(execution, true, Some(&first_digest))?,
        text: text.to_owned(),
        predecessor_digest: Some(
            first["outputDigest"]
                .as_str()
                .ok_or(Error::Host)?
                .to_owned(),
        ),
        outcome_profile,
        expected_digest: packet.expected_digest().map(str::to_owned),
    };
    // The digest lane's admission ended with its retained result. The verifier needs its
    // own, bound to that exact result.
    let assignment = Assignment {
        execution,
        role: "verifier",
        digest: &verifier_input.assignment_digest,
        dependency: Some(&first_digest),
    };
    let (admission, nonce) = admit_live(exchange, packet, &assignment)?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        worker(Role::Verifier, &verifier_worker),
        Some(&first_bytes),
        fresh,
    )?;
    let stop = Stop {
        exchange,
        packet,
        nonce,
        assignment,
    };
    run_worker(
        &installation.verifier,
        Role::Verifier,
        &verifier_input,
        claim,
        fresh,
        &stop,
        installation.qualification_gate.as_ref(),
    )?;
    Ok(())
}

/// The committed termination of either lane, as the host reports it on every later read. A
/// termination is never a result: the execution has no receipt.
pub(super) fn terminated(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    packet: &Packet,
) -> Result<Option<Value>, Error> {
    let [digest_worker, verifier_worker] = enrollments(packet)?;
    for (role, enrolled) in [
        (Role::Digest, &digest_worker),
        (Role::Verifier, &verifier_worker),
    ] {
        let Some(evidence) = db::lookup(dir, execution, association, worker(role, enrolled))?
        else {
            continue;
        };
        if let Some(termination) = evidence.termination {
            let entry_bytes = evidence.entry.ok_or(Error::Host)?;
            let entry = super::strict_json(&entry_bytes).map_err(|_| Error::Host)?;
            let challenge = entry["challenge"].as_str().ok_or(Error::Host)?;
            let frame: Entry = serde_json::from_value(entry.clone()).map_err(|_| Error::Host)?;
            if challenge.len() != 32
                || !challenge.bytes().all(|byte| byte.is_ascii_hexdigit())
                || !frame.matches(role, challenge)
                || canonical_bytes(&entry).map_err(|_| Error::Host)? != entry_bytes
            {
                return Err(Error::Host);
            }
            let observation =
                super::strict_json(&termination.observation).map_err(|_| Error::Host)?;
            let stop_digest = observation["stopDigest"].as_str().ok_or(Error::Host)?;
            psyche_core::digest::Sha256Digest::parse(stop_digest).map_err(|_| Error::Host)?;
            if observation
                != json!({"stopDigest": stop_digest, "exitCode": observation["exitCode"], "signal": observation["signal"]})
                || !observation["exitCode"].is_null()
                || observation["signal"] != 9
                || canonical_bytes(&observation).map_err(|_| Error::Host)?
                    != termination.observation
            {
                return Err(Error::Host);
            }
            let expected = if role == Role::Digest {
                packet.assignment_digest(execution, false, None)?
            } else {
                let first = db::lookup(
                    dir,
                    execution,
                    association,
                    worker(Role::Digest, &digest_worker),
                )?
                .ok_or(Error::Host)?;
                let entry = super::strict_json(&first.entry.ok_or(Error::Host)?)
                    .map_err(|_| Error::Host)?;
                let result = super::strict_json(&first.result.ok_or(Error::Host)?)
                    .map_err(|_| Error::Host)?;
                if result["entryDigest"] != json!(digest(&entry).map_err(|_| Error::Host)?) {
                    return Err(Error::Host);
                }
                let first_digest = digest(&result).map_err(|_| Error::Host)?.to_string();
                packet.assignment_digest(execution, true, Some(&first_digest))?
            };
            if termination.assignment != expected {
                return Err(Error::Host);
            }
            return Ok(Some(json!({
                "status": "worker_terminated",
                "executionId": execution,
                "role": match role {
                    Role::Digest => "digest",
                    Role::Verifier => "verifier",
                },
                "assignmentDigest": termination.assignment,
            })));
        }
    }
    Ok(None)
}

pub(super) fn result(
    dir: &Path,
    execution: &str,
    association: &Association<'_>,
    packet: &Packet,
) -> Result<Option<Value>, Error> {
    let [digest_worker, verifier_worker] = enrollments(packet)?;
    let retained = |role, enrolled| -> Result<Option<Value>, Error> {
        let Some(evidence) = db::lookup(dir, execution, association, worker(role, enrolled))?
        else {
            return Ok(None);
        };
        let (Some(entry), Some(result)) = (evidence.entry, evidence.result) else {
            return Ok(None);
        };
        let entry = super::strict_json(&entry).map_err(|_| Error::Host)?;
        let result = super::strict_json(&result).map_err(|_| Error::Host)?;
        if result["entryDigest"] != json!(digest(&entry).map_err(|_| Error::Host)?) {
            return Err(Error::Host);
        }
        Ok(Some(result))
    };
    match (
        retained(Role::Digest, &digest_worker)?,
        retained(Role::Verifier, &verifier_worker)?,
    ) {
        (Some(digest), Some(verifier)) => {
            Ok(Some(packet.pair_result(execution, &digest, &verifier)?))
        }
        _ => Ok(None),
    }
}

/// The signal that ended a reaped worker, where the platform reports one.
#[cfg(unix)]
fn signal(status: std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

/// The signal that ended a reaped worker, where the platform reports one.
#[cfg(not(unix))]
fn signal(_: std::process::ExitStatus) -> Option<i32> {
    None
}
