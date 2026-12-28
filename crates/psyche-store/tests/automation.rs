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

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(16))]
    #[test]
    fn lost_response_lookup_is_scoped_to_both_producer_and_invocation(
        producer in "[a-z]{1,16}", key in "[a-z0-9:]{8,32}", packet in proptest::collection::vec(proptest::num::u8::ANY, 1..128)
    ) {
        let root=tempfile::tempdir().unwrap();
        let dir=root.path().join("private");
        let association=Association{producer:&producer,invocation:&key,attempt:"attempt",packet:&packet,pin:b"pin"};
        let lookup=|p:&str,k:&str|automation::invocation_packet(&dir,p,k).unwrap();
        proptest::prop_assert_eq!(lookup(&producer,&key),None);
        proptest::prop_assert!(!dir.exists());
        let original=automation::reserve(&dir,&association,b"test permit",|_|true).unwrap();
        proptest::prop_assert_eq!(lookup(&producer,&format!("{key}x")),None);
        proptest::prop_assert_eq!(lookup(&format!("{producer}x"),&key),None);
        let other=format!("{producer}x");
        let foreign=Association{producer:&other,packet:b"other",..association};
        let second=automation::reserve(&dir,&foreign,b"test permit",|_|true).unwrap();
        proptest::prop_assert_ne!(original.execution,second.execution);
        proptest::prop_assert_eq!(lookup(&other,&key),Some(b"other".to_vec()));
        proptest::prop_assert_eq!(lookup(&producer,&key),Some(packet));
        proptest::prop_assert_eq!(automation::host_count(&dir).unwrap(),0);
    }
}
