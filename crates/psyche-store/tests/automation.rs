//! A host can disappear after entering the operation and before committing its output.
use psyche_store::automation::{self, Association, HostEntry};

#[test]
fn interrupted_host_entry_preserves_original_reservation_and_independent_count() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("private");
    let association = Association {
        producer: "local",
        invocation: "invocation",
        attempt: "attempt",
        packet: b"original",
        pin: b"independent",
    };
    let first = automation::reserve(&dir, &association, b"test permit", |_| true).unwrap();
    assert!(first.first);
    drop(HostEntry::enter(&dir, &first.execution, &association, || true).unwrap());
    assert_eq!(automation::host_count(&dir).unwrap(), 1);
    let replay = automation::reserve(&dir, &association, b"test permit", |_| false).unwrap();
    assert!(!replay.first);
    assert_eq!(replay.execution, first.execution);
    assert_eq!(
        automation::host_result(&dir, &first.execution, &association).unwrap(),
        None
    );
    // Even an independently restored caller presenting the same reservation cannot enter the host twice.
    assert!(HostEntry::enter(&dir, &first.execution, &association, || true).is_err());
    assert_eq!(automation::host_count(&dir).unwrap(), 1);
}

#[test]
fn host_rechecks_exact_reservation_and_expiry_before_observing_an_entry() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("private");
    let original = Association {
        producer: "local",
        invocation: "key",
        attempt: "attempt",
        packet: b"complete packet",
        pin: b"independent",
    };
    let first = automation::reserve(&dir, &original, b"test permit", |_| true).unwrap();
    let changed = Association {
        packet: b"changed",
        ..original
    };
    assert!(HostEntry::enter(&dir, &first.execution, &changed, || true).is_err());
    assert!(HostEntry::enter(&dir, &first.execution, &original, || false).is_err());
    assert_eq!(automation::host_count(&dir).unwrap(), 0);
}
