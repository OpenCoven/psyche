//! Installed opt-in pair with worker process evidence separate from receipt storage.
use super::pair_worker::{self as io_wire, Entry, Input, Outcome, Output, Role};
use super::{Association, Error, LiveExchange, Packet, canonical_bytes};
use psyche_core::digest::digest;
use psyche_coven::automation::{Assignment, Challenge, WorkerPermit, pair::Workers, role_catalog};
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
}

/// The owner's role-catalog enrollment: the exact enrollment the producer must sign, and
/// the executables of catalog v1's digest and verifier lanes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RoleCatalogConfiguration {
    enrollment: Value,
    digest_executable: PathBuf,
    verifier_executable: PathBuf,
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
            },
        })
    }
}

pub(super) struct Installation {
    _snapshot: tempfile::TempDir,
    digest: PathBuf,
    verifier: PathBuf,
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
        })
    }
}

enum Frame {
    Entry(Value),
    Terminal(Value),
    Eof,
}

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
        let mut bytes = Vec::new();
        io_wire::write_frame(&mut bytes, input).map_err(|_| Error::Host)?;
        thread::spawn(move || {
            use std::io::Write;
            let _ = {
                let mut stdin = stdin;
                stdin.write_all(&bytes)
            };
        });
        let Frame::Terminal(terminal) = read()? else {
            return Err(Error::Host);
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
        Ok((state, terminal))
    })();
    if attempt.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    attempt
}

fn run_worker(
    binary: &Path,
    role: Role,
    input: &Input,
    claim: db::Claim,
    fresh: impl FnOnce() -> bool,
) -> Result<Value, Error> {
    let ((entered, entry), terminal) = converse(
        binary,
        input,
        |frame, challenge| {
            let entry: Entry = serde_json::from_value(frame).map_err(|_| Error::Host)?;
            if !entry.matches(role, challenge) {
                return Err(Error::Host);
            }
            let entry_bytes = canonical_bytes(&entry).map_err(|_| Error::Host)?;
            Ok((claim.observe_entry(&entry_bytes)?, entry))
        },
        fresh,
    )?;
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
    entered.retain(&bytes)?;
    Ok(result)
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
    let challenge = Challenge::new()?;
    let raw = exchange(&challenge.worker_frame(assignment))?;
    Ok(challenge.answer_worker(packet, &raw, assignment, OffsetDateTime::now_utc())?)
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
    let admission = admit(
        exchange,
        packet,
        &Assignment {
            execution,
            role: "digest",
            digest: &digest_input.assignment_digest,
            dependency: None,
        },
    )?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        worker(Role::Digest, &digest_worker),
        None,
        fresh,
    )?;
    let first = run_worker(
        &installation.digest,
        Role::Digest,
        &digest_input,
        claim,
        fresh,
    )?;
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
    let admission = admit(
        exchange,
        packet,
        &Assignment {
            execution,
            role: "verifier",
            digest: &verifier_input.assignment_digest,
            dependency: Some(&first_digest),
        },
    )?;
    let fresh = || admission.fresh(packet, OffsetDateTime::now_utc());
    let claim = db::reserve(
        dir,
        execution,
        association,
        worker(Role::Verifier, &verifier_worker),
        Some(&first_bytes),
        fresh,
    )?;
    run_worker(
        &installation.verifier,
        Role::Verifier,
        &verifier_input,
        claim,
        fresh,
    )?;
    Ok(())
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
