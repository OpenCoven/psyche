//! Acceptance of independently observed automation workers.
#![allow(clippy::unwrap_used)]
use psyche_store::automation::{
    self, Association, Error,
    pair::{self, Role, Worker},
};

#[test]
fn second_worker_requires_the_exact_retained_first_result() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let association = Association {
        producer: "producer",
        invocation: "invocation",
        attempt: "attempt",
        packet: b"authenticated pair packet",
        pin: b"independent producer pin",
    };
    let execution = automation::reserve(&dir, &association, b"permit", |_| true)
        .unwrap()
        .execution;
    let digest = Worker {
        role: Role::Digest,
        enrollment: b"pinned digest worker",
    };
    let verifier = Worker {
        role: Role::Verifier,
        enrollment: b"pinned verifier",
    };

    assert!(matches!(
        pair::reserve(
            &dir,
            &execution,
            &association,
            verifier,
            Some(b"output"),
            || true
        ),
        Err(Error::Conflict)
    ));
    let first = pair::reserve(&dir, &execution, &association, digest, None, || true).unwrap();
    assert_eq!(pair::counts(&dir).unwrap(), [0, 0]);
    assert!(matches!(
        pair::reserve(&dir, &execution, &association, digest, None, || true),
        Err(Error::Conflict)
    ));
    let first = first.observe_entry(b"digest entry").unwrap();
    assert_eq!(pair::counts(&dir).unwrap(), [1, 0]);
    assert!(matches!(
        pair::reserve(
            &dir,
            &execution,
            &association,
            verifier,
            Some(b"output"),
            || true
        ),
        Err(Error::Conflict)
    ));
    first.retain(b"output").unwrap();
    assert!(matches!(
        pair::reserve(
            &dir,
            &execution,
            &association,
            verifier,
            Some(b"changed"),
            || true
        ),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        pair::reserve(
            &dir,
            &execution,
            &association,
            verifier,
            Some(b"output"),
            || false
        ),
        Err(Error::Expired)
    ));
    let second = pair::reserve(
        &dir,
        &execution,
        &association,
        verifier,
        Some(b"output"),
        || true,
    )
    .unwrap()
    .observe_entry(b"verifier entry")
    .unwrap();
    second.retain(b"verifier result").unwrap();
    assert_eq!(pair::counts(&dir).unwrap(), [1, 1]);

    // Reopen from independent reads after all writer handles have left scope.
    let first = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    let second = pair::lookup(&dir, &execution, &association, verifier)
        .unwrap()
        .unwrap();
    assert_eq!(first.entry.as_deref(), Some(&b"digest entry"[..]));
    assert_eq!(first.result.as_deref(), Some(&b"output"[..]));
    assert_eq!(second.entry.as_deref(), Some(&b"verifier entry"[..]));
    assert_eq!(second.result.as_deref(), Some(&b"verifier result"[..]));
    assert_eq!(automation::host_count(&dir).unwrap(), 0);
}

#[test]
fn unknown_worker_entry_stays_unresolved_and_cannot_reserve_again() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let association = Association {
        producer: "producer",
        invocation: "invocation",
        attempt: "attempt",
        packet: b"authenticated pair packet",
        pin: b"independent producer pin",
    };
    let execution = automation::reserve(&dir, &association, b"permit", |_| true)
        .unwrap()
        .execution;
    let digest = Worker {
        role: Role::Digest,
        enrollment: b"pinned digest worker",
    };
    let changed = Worker {
        role: Role::Digest,
        enrollment: b"other worker",
    };
    let reservation = pair::reserve(&dir, &execution, &association, digest, None, || true).unwrap();
    drop(reservation);
    let pending = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!((pending.entry, pending.result), (None, None));
    assert!(matches!(
        pair::lookup(&dir, &execution, &association, changed),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        pair::reserve(&dir, &execution, &association, digest, None, || true),
        Err(Error::Conflict)
    ));
    assert_eq!(pair::counts(&dir).unwrap(), [0, 0]);
}

const ASSIGNMENT: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn entered_digest(
    dir: &std::path::Path,
) -> (String, Association<'static>, Worker<'static>, pair::Entered) {
    let association = Association {
        producer: "producer",
        invocation: "invocation",
        attempt: "attempt",
        packet: b"authenticated pair packet",
        pin: b"independent producer pin",
    };
    let execution = automation::reserve(dir, &association, b"permit", |_| true)
        .unwrap()
        .execution;
    let digest = Worker {
        role: Role::Digest,
        enrollment: b"pinned digest worker",
    };
    let entered = pair::reserve(dir, &execution, &association, digest, None, || true)
        .unwrap()
        .observe_entry(b"digest entry")
        .unwrap();
    (execution, association, digest, entered)
}

fn user_version(dir: &std::path::Path) -> u32 {
    rusqlite::Connection::open(dir.join("automation-pair-host.sqlite3"))
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

#[test]
fn termination_upgrades_the_ledger_once_and_survives_reopen() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let (execution, association, digest, entered) = entered_digest(&dir);
    assert_eq!(user_version(&dir), 1);
    let pending = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!(pending.termination, None);

    entered
        .terminate(ASSIGNMENT, b"exit: signal 9", 1_765_000_000_000)
        .unwrap();
    assert_eq!(user_version(&dir), 2);
    let stopped = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!(stopped.entry.as_deref(), Some(&b"digest entry"[..]));
    assert_eq!(stopped.result, None);
    assert_eq!(
        stopped.termination,
        Some(pair::Termination {
            assignment: ASSIGNMENT.to_owned(),
            observation: b"exit: signal 9".to_vec(),
            terminated_ms: 1_765_000_000_000,
        })
    );
    // The physical entry count is unchanged and the worker cannot be claimed again.
    assert_eq!(pair::counts(&dir).unwrap(), [1, 0]);
    assert!(matches!(
        pair::reserve(&dir, &execution, &association, digest, None, || true),
        Err(Error::Conflict)
    ));
    // A second home's upgraded ledger still opens for a later worker of the same pair.
    assert!(matches!(
        pair::reserve(
            &dir,
            &execution,
            &association,
            Worker {
                role: Role::Verifier,
                enrollment: b"pinned verifier"
            },
            Some(b"output"),
            || true
        ),
        Err(Error::Conflict)
    ));
}

#[test]
fn a_committed_result_excludes_a_termination_and_the_reverse() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let (execution, association, digest, entered) = entered_digest(&dir);
    entered.retain(b"output").unwrap();

    // The result won. The database refuses a termination for the same worker even when written
    // directly, after an upgrade, and the retained result is unchanged.
    let db = rusqlite::Connection::open(dir.join("automation-pair-host.sqlite3")).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    for stmt in [
        "CREATE TABLE terminations (execution TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('digest','verifier')), assignment TEXT NOT NULL CHECK(length(assignment)=71 AND substr(assignment,1,7)='sha256:' AND substr(assignment,8) NOT GLOB '*[^0-9a-f]*'), observation BLOB NOT NULL, terminated_ms INTEGER NOT NULL CHECK(terminated_ms>=0), PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT",
        "CREATE TRIGGER terminations_after_result BEFORE INSERT ON terminations WHEN EXISTS (SELECT 1 FROM results WHERE execution=NEW.execution AND role=NEW.role) BEGIN SELECT RAISE(ABORT,'result_committed'); END",
        "CREATE TRIGGER results_after_termination BEFORE INSERT ON results WHEN EXISTS (SELECT 1 FROM terminations WHERE execution=NEW.execution AND role=NEW.role) BEGIN SELECT RAISE(ABORT,'worker_terminated'); END",
    ] {
        db.execute(stmt, []).unwrap();
    }
    db.pragma_update(None, "user_version", 2).unwrap();
    db.execute_batch("COMMIT").unwrap();
    let refused = db.execute(
        "INSERT INTO terminations VALUES (?,?,?,?,?)",
        rusqlite::params![execution, "digest", ASSIGNMENT, b"exit".to_vec(), 1_i64],
    );
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("result_committed")
    );
    drop(db);
    let kept = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!(kept.result.as_deref(), Some(&b"output"[..]));
    assert_eq!(kept.termination, None);

    // The reverse ordering: a terminated worker's result is refused by the database.
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let (execution, association, digest, entered) = entered_digest(&dir);
    entered.terminate(ASSIGNMENT, b"exit", 7).unwrap();
    let db = rusqlite::Connection::open(dir.join("automation-pair-host.sqlite3")).unwrap();
    let refused = db.execute(
        "INSERT INTO results VALUES (?,?,?)",
        rusqlite::params![execution, "digest", b"late".to_vec()],
    );
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("worker_terminated")
    );
    drop(db);
    let stopped = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!(stopped.result, None);
    assert!(stopped.termination.is_some());
}

#[test]
fn termination_rejects_malformed_evidence_and_unknown_versions() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let (execution, association, digest, entered) = entered_digest(&dir);
    // A malformed assignment digest is refused by the table constraint and leaves the worker pending.
    assert!(matches!(
        entered.terminate("sha256:XYZ", b"exit", 1),
        Err(Error::Storage)
    ));
    let pending = pair::lookup(&dir, &execution, &association, digest)
        .unwrap()
        .unwrap();
    assert_eq!((pending.result, pending.termination), (None, None));
    assert_eq!(pair::counts(&dir).unwrap(), [1, 0]);

    // A ledger claiming an unknown later version is refused rather than read.
    let db = rusqlite::Connection::open(dir.join("automation-pair-host.sqlite3")).unwrap();
    db.pragma_update(None, "user_version", 3).unwrap();
    drop(db);
    assert!(pair::lookup(&dir, &execution, &association, digest).is_err());
    assert!(pair::counts(&dir).is_err());
}

#[test]
fn a_partial_version_two_schema_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let (execution, association, digest, entered) = entered_digest(&dir);
    drop(entered);
    // Version 2 without its exclusion triggers is not the declared schema.
    let db = rusqlite::Connection::open(dir.join("automation-pair-host.sqlite3")).unwrap();
    db.execute(
        "CREATE TABLE terminations (execution TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('digest','verifier')), assignment TEXT NOT NULL CHECK(length(assignment)=71 AND substr(assignment,1,7)='sha256:' AND substr(assignment,8) NOT GLOB '*[^0-9a-f]*'), observation BLOB NOT NULL, terminated_ms INTEGER NOT NULL CHECK(terminated_ms>=0), PRIMARY KEY(execution,role), FOREIGN KEY(execution,role) REFERENCES entries(execution,role)) STRICT",
        [],
    )
    .unwrap();
    db.pragma_update(None, "user_version", 2).unwrap();
    drop(db);
    assert!(matches!(
        pair::lookup(&dir, &execution, &association, digest),
        Err(Error::Storage)
    ));
}
