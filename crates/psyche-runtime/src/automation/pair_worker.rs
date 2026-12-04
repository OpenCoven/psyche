//! Closed stdio protocol for the two separately installed digest workers.
use psyche_core::{contracts::strict_json, digest::Sha256Digest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, BufReader, Read, Write};

const ENTRY_PROFILE: &str = "psyche.automation.worker-entry.v1";
const MAX_FRAME: u64 = 32 * 1024;
const MAX_TEXT: usize = 4096;

/// The fixed role of an installed worker binary.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Hash the exact signed input.
    Digest,
    /// Compare independently computed digest to the retained predecessor digest.
    Verifier,
}

/// A first frame sent from the worker before enclosing runtime sends any input.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    profile: String,
    role: Role,
    challenge: String,
}

impl Entry {
    /// Verifies the frame from the expected worker process for this fresh launch.
    pub fn matches(&self, role: Role, challenge: &str) -> bool {
        self.profile == ENTRY_PROFILE && self.role == role && self.challenge == challenge
    }
}

/// The complete bounded input with no ambient execution grants.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    /// Commitment to the original authenticated attempt and current assignment.
    pub assignment_digest: String,
    /// Exact signed UTF-8 text approved for this worker by the runtime.
    pub text: String,
    /// Digest produced and retained by the first worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
}

/// Actual worker response bound to its one assigned invocation.
#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Output {
    /// Enrolled role that entered this assignment.
    pub role: Role,
    /// The original assignment commitment supplied via its private pipe.
    pub assignment_digest: String,
    /// Digest computed independently by this worker.
    pub output_digest: String,
    /// Digest taken from the immutable first worker's result on verifier entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub predecessor_digest: Option<String>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "worker frame was refused")
}

fn digest(text: &str) -> String {
    let bytes = Sha256::digest(text.as_bytes());
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// Reads one size-bounded JSON line and rejects duplicate fields and noncanonical shapes.
pub fn read_frame<T: for<'de> Deserialize<'de>>(input: &mut impl BufRead) -> io::Result<T> {
    let mut bytes = Vec::new();
    input.take(MAX_FRAME + 1).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 > MAX_FRAME || bytes.last() != Some(&b'\n') {
        return Err(invalid());
    }
    let value = strict_json(&bytes).map_err(|_| invalid())?;
    serde_json::from_value(value).map_err(|_| invalid())
}

/// Writes a size-bounded JSON line.
pub fn write_frame(output: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(frame).map_err(|_| invalid())?;
    if bytes.len() as u64 >= MAX_FRAME {
        return Err(invalid());
    }
    output.write_all(&bytes)?;
    output.write_all(b"\n")?;
    output.flush()
}

/// Independently checks that the worker returned the expected response for the exact input.
pub fn validate(role: Role, input: &Input, output: &Output) -> io::Result<()> {
    if &evaluate(role, input)? != output {
        return Err(invalid());
    }
    Ok(())
}

fn evaluate(role: Role, input: &Input) -> io::Result<Output> {
    if input.text.len() > MAX_TEXT || Sha256Digest::parse(&input.assignment_digest).is_err() {
        return Err(invalid());
    }
    let output_digest = digest(&input.text);
    match (role, input.predecessor_digest.as_deref()) {
        (Role::Digest, None) => {}
        (Role::Verifier, Some(expected)) if expected == output_digest => {}
        _ => return Err(invalid()),
    }
    Ok(Output {
        role,
        assignment_digest: input.assignment_digest.clone(),
        output_digest,
        predecessor_digest: input.predecessor_digest.clone(),
    })
}

/// Entry point for a standalone worker with a compile-time fixed role.
pub fn main(role: Role) -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let challenge = args.next().ok_or_else(invalid)?;
    if challenge.len() != 32
        || !challenge.bytes().all(|byte| byte.is_ascii_hexdigit())
        || args.next().is_some()
    {
        return Err(invalid());
    }
    let mut output = io::stdout().lock();
    write_frame(
        &mut output,
        &Entry {
            profile: ENTRY_PROFILE.to_owned(),
            role,
            challenge,
        },
    )?;
    let mut input = BufReader::new(io::stdin().lock());
    let frame = read_frame(&mut input)?;
    if !input.fill_buf()?.is_empty() {
        return Err(invalid());
    }
    write_frame(&mut output, &evaluate(role, &frame)?)
}
