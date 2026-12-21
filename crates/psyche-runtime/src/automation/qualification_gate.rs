//! Owner-local synchronization for installed qualification runners.
//!
//! The opt-in gate can only delay the current process. It cannot create a permit, alter a
//! protocol frame or change retained evidence. Production executions do not set either
//! environment variable and take the no-op path.

use serde::Deserialize;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_millis(2);

pub(super) const BEFORE_HOST_CHALLENGE: &str = "before-host-challenge";
pub(super) const DIGEST_ENTERED: &str = "digest-entered";
pub(super) const VERIFIER_ENTERED: &str = "verifier-entered";
pub(super) const BEFORE_VERIFIER_RESULT: &str = "before-verifier-result";

/// One explicitly configured qualification checkpoint. It can only delay the consumer.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Gate {
    directory: PathBuf,
    point: String,
}

impl Gate {
    /// Holds this process when `point` is the one selected by the owner configuration.
    pub(super) fn checkpoint(&self, point: &str) -> io::Result<()> {
        if !known(&self.point) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid qualification gate",
            ));
        }
        if self.point == point {
            hold(&self.directory, point, LIMIT)
        } else {
            Ok(())
        }
    }
}

fn hold(directory: &Path, point: &str, limit: Duration) -> io::Result<()> {
    if !known(point) || !directory.is_absolute() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "invalid qualification gate",
        ));
    }
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.is_dir()
        || metadata.file_type().is_symlink()
        || !private(&metadata)
        || directory.canonicalize()? != directory
    {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "unsafe qualification gate directory",
        ));
    }
    let reached = marker(directory, point, "reached");
    let release = marker(directory, point, "release");
    if release.exists() {
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "stale qualification gate release",
        ));
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&reached)?;
    let deadline = Instant::now() + limit;
    while !release.is_file() {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "qualification gate timed out",
            ));
        }
        thread::sleep(PAUSE);
    }
    fs::remove_file(release)
}

#[cfg(unix)]
fn private(metadata: &fs::Metadata) -> bool {
    metadata.permissions().mode() & 0o777 == 0o700
}

#[cfg(not(unix))]
fn private(_metadata: &fs::Metadata) -> bool {
    false
}

fn known(point: &str) -> bool {
    matches!(
        point,
        "before-implementer-permit"
            | "before-reviewer-permit"
            | "after-implementer-claim"
            | BEFORE_HOST_CHALLENGE
            | DIGEST_ENTERED
            | VERIFIER_ENTERED
            | BEFORE_VERIFIER_RESULT
    )
}

fn marker(directory: &Path, point: &str, state: &str) -> PathBuf {
    directory.join(format!("{point}.{state}"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_private_fresh_gate_holds_and_releases_one_exact_point() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let directory = root.path().canonicalize().unwrap();
        let held = directory.clone();
        let (send, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            send.send(()).unwrap();
            hold(&held, DIGEST_ENTERED, Duration::from_secs(2))
        });
        receive.recv().unwrap();
        let reached = marker(&directory, DIGEST_ENTERED, "reached");
        let deadline = Instant::now() + Duration::from_secs(2);
        while !reached.is_file() && Instant::now() < deadline {
            thread::sleep(PAUSE);
        }
        assert!(reached.is_file());
        fs::write(marker(&directory, DIGEST_ENTERED, "release"), []).unwrap();
        worker.join().unwrap().unwrap();
        assert!(!marker(&directory, DIGEST_ENTERED, "release").exists());
    }

    #[test]
    fn unsafe_stale_and_unknown_gates_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let directory = root.path().canonicalize().unwrap();
        assert_eq!(
            hold(&directory, DIGEST_ENTERED, Duration::ZERO)
                .unwrap_err()
                .kind(),
            ErrorKind::PermissionDenied
        );
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            hold(&directory, "another-point", Duration::ZERO)
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidInput
        );
        fs::write(marker(&directory, DIGEST_ENTERED, "release"), []).unwrap();
        assert_eq!(
            hold(&directory, DIGEST_ENTERED, Duration::ZERO)
                .unwrap_err()
                .kind(),
            ErrorKind::AlreadyExists
        );
    }
}
