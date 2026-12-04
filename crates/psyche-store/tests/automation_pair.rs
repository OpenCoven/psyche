//! Acceptance of independently observed automation workers.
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
