#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::{
    path::PathBuf,
    sync::{Arc, Barrier},
};

use psyche_core::digest::Sha256Digest;
use psyche_store::{
    Store, StoreError,
    receipt_verification::{
        VerificationDecision as Decision, VerificationEvidence, VerificationInput,
    },
};
use rusqlite::Connection;

fn database() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("private").join("psyche.sqlite3");
    (root, path)
}

fn input() -> VerificationInput {
    VerificationInput {
        request: include_bytes!("../../psyche-coven/tests/fixtures/execution-request-launch.json")
            .to_vec(),
        context: include_bytes!("../../../profiles/build-receipt-binding/golden/context.json")
            .to_vec(),
        allowed_signers: include_bytes!(
            "../../../profiles/build-receipt-binding/golden/allowed_signers"
        )
        .to_vec(),
    }
}

fn evidence() -> VerificationEvidence {
    VerificationEvidence {
        receipt: Some(
            include_bytes!("../../../profiles/build-receipt-binding/golden/receipt.json").to_vec(),
        ),
        binding: Some(
            include_bytes!("../../../profiles/build-receipt-binding/golden/binding.json").to_vec(),
        ),
        signature: Some(
            include_bytes!("../../../profiles/build-receipt-binding/golden/binding.sig").to_vec(),
        ),
    }
}

#[test]
fn registrations_reopen_with_immutable_independent_trust_and_context() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let original = input();
    let first = store.register_verification(&original).unwrap();
    assert_eq!(first.decision, Decision::RecoveryRequired);
    assert_eq!(first.observation_count, 0);
    assert_eq!(store.register_verification(&original).unwrap(), first);

    let mut replacement = input();
    replacement.allowed_signers = b"replacement".to_vec();
    assert!(matches!(
        store.register_verification(&replacement),
        Err(StoreError::VerificationRegistrationConflict)
    ));

    let mut changed = input();
    changed.context = String::from_utf8(changed.context)
        .unwrap()
        .replace("terminal", "ambiguous")
        .into_bytes();
    assert!(matches!(
        store.register_verification(&changed),
        Err(StoreError::VerificationRegistrationConflict)
    ));

    let mut independent = input();
    independent.context = String::from_utf8(independent.context)
        .unwrap()
        .replace("fixture-task", "other-task")
        .into_bytes();
    let second = store.register_verification(&independent).unwrap();
    assert_ne!(first.verification_id, second.verification_id);

    independent.request = String::from_utf8(independent.request)
        .unwrap()
        .replace("principal:val", "principal:other")
        .into_bytes();
    assert!(matches!(
        store.register_verification(&independent),
        Err(StoreError::VerificationRegistrationConflict)
    ));

    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.verification_input(&first.verification_id).unwrap(),
        original
    );
    assert_eq!(
        store.inspect_verification(&second.verification_id).unwrap(),
        second
    );
}

#[test]
fn ambiguous_original_survives_refusals_authenticated_conflict_and_restart() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    let first = evidence();
    let original = store
        .append_verification(&id, &first, Decision::ReconciliationRequired)
        .unwrap();
    assert_eq!(
        original.original_decision,
        Some(Decision::ReconciliationRequired)
    );

    let mut other = first.clone();
    other.receipt = Some(b"different receipt".to_vec());
    let conflict = store
        .append_verification(&id, &other, Decision::BindingVerified)
        .unwrap();
    assert_eq!(conflict.decision, Decision::ConflictingEvidence);
    assert_eq!(conflict.quarantine_count, 1);
    assert_eq!(
        store
            .append_verification(&id, &other, Decision::BindingVerified)
            .unwrap(),
        conflict
    );

    let missing = VerificationEvidence::default();
    assert!(matches!(
        store.append_verification(&id, &missing, Decision::BindingVerified),
        Err(StoreError::InvalidVerification)
    ));
    let result = store
        .append_verification(&id, &missing, Decision::RecoveryRequired)
        .unwrap();
    assert_eq!(result.decision, Decision::RecoveryRequired);
    assert_eq!(
        result.original_receipt_digest,
        original.original_receipt_digest
    );
    assert_eq!(result.observation_count, 3);
    store.prune(time::OffsetDateTime::now_utc()).unwrap();
    assert_eq!(store.inspect_verification(&id).unwrap(), result);
    drop(store);

    let store = Store::open(&path).unwrap();
    assert_eq!(store.inspect_verification(&id).unwrap(), result);
    let db = Connection::open(&path).unwrap();
    let bytes: (Vec<u8>, Vec<u8>, Vec<u8>, String) = db.query_row(
        "SELECT receipt, binding, signature, effective_code FROM receipt_verification_observations_v1 WHERE verification_id=?1 AND sequence=2",
        [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    ).unwrap();
    assert_eq!(
        bytes,
        (
            other.receipt.unwrap(),
            other.binding.unwrap(),
            other.signature.unwrap(),
            "conflicting_evidence".into()
        )
    );
}

#[test]
fn concurrent_accepted_receipts_leave_one_original_after_reopen() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    drop(store);

    let barrier = Arc::new(Barrier::new(2));
    let workers: Vec<_> = [b"first".as_slice(), b"second".as_slice()]
        .into_iter()
        .map(|receipt| {
            let path = path.clone();
            let id = id.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                let mut observation = evidence();
                observation.receipt = Some(receipt.to_vec());
                barrier.wait();
                (
                    receipt,
                    store
                        .append_verification(&id, &observation, Decision::BindingVerified)
                        .unwrap()
                        .decision,
                )
            })
        })
        .collect();
    let outcomes: Vec<_> = workers.into_iter().map(|t| t.join().unwrap()).collect();
    let winner = outcomes
        .iter()
        .find(|(_, decision)| *decision == Decision::BindingVerified)
        .unwrap();
    assert_eq!(
        outcomes
            .iter()
            .filter(|(_, d)| *d == Decision::ConflictingEvidence)
            .count(),
        1
    );
    let summary = Store::open(&path)
        .unwrap()
        .inspect_verification(&id)
        .unwrap();
    assert_eq!(
        summary.original_receipt_digest,
        Some(Sha256Digest::from_raw_bytes(winner.0))
    );
    assert_eq!(summary.observation_count, 2);
    assert_eq!(summary.quarantine_count, 1);
}

#[test]
fn oversize_inputs_and_tampered_evidence_fail_closed() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let mut oversized = input();
    oversized.allowed_signers.resize(65_537, b'x');
    assert!(matches!(
        store.register_verification(&oversized),
        Err(StoreError::InvalidVerification)
    ));
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    let original = evidence();
    let mut oversized = original.clone();
    oversized.signature = Some(vec![0; 65_537]);
    assert!(matches!(
        store.append_verification(&id, &oversized, Decision::UntrustedIssuer),
        Err(StoreError::InvalidVerification)
    ));
    store
        .append_verification(&id, &original, Decision::BindingVerified)
        .unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE receipt_verification_observations_v1 SET receipt=x'00' WHERE verification_id=?1",
        [&id],
    )
    .unwrap();
    assert!(matches!(
        store.inspect_verification(&id),
        Err(StoreError::DatabaseCorruption)
    ));
    assert!(matches!(
        store.append_verification(&id, &original, Decision::BindingVerified),
        Err(StoreError::DatabaseCorruption)
    ));
}

#[test]
fn adjunct_is_optional_and_unknown_or_incomplete_schema_fails_closed() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let db = Connection::open(&path).unwrap();
    let objects: u32 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'receipt_verification_*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(objects, 0);
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    assert_eq!(
        store.schema_version().unwrap(),
        psyche_store::CURRENT_DATABASE_VERSION
    );
    store
        .append_verification(&id, &evidence(), Decision::BindingVerified)
        .unwrap();
    db.execute(
        "DELETE FROM receipt_verification_observations_v1 WHERE verification_id=?1",
        [&id],
    )
    .unwrap();
    assert!(matches!(
        store.inspect_verification(&id),
        Err(StoreError::DatabaseCorruption)
    ));
    drop(store);
    db.execute("DROP TABLE receipt_verification_observations_v1", [])
        .unwrap();
    assert!(matches!(
        Store::open(&path),
        Err(StoreError::DatabaseCorruption)
    ));

    let (_root, future_path) = database();
    drop(Store::open(&future_path).unwrap());
    let future = Connection::open(&future_path).unwrap();
    future
        .execute(
            "CREATE TABLE receipt_verification_registrations_v2 (value INTEGER) STRICT",
            [],
        )
        .unwrap();
    assert!(matches!(
        Store::open(&future_path),
        Err(StoreError::DatabaseCorruption)
    ));
}

#[test]
fn denials_and_preexisting_conflicts_do_not_establish_an_original() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    let good = evidence();
    let mut bad = good.clone();
    bad.signature = Some(Vec::new());
    let denied = store
        .append_verification(&id, &bad, Decision::UntrustedIssuer)
        .unwrap();
    assert_eq!(denied.original_receipt_digest, None);
    let quarantined = store
        .append_verification(&id, &bad, Decision::ConflictingEvidence)
        .unwrap();
    assert_eq!(quarantined.original_receipt_digest, None);
    assert_eq!(quarantined.quarantine_count, 1);
    let accepted = store
        .append_verification(&id, &good, Decision::BindingVerified)
        .unwrap();
    assert_eq!(accepted.original_decision, Some(Decision::BindingVerified));
    let ambiguous = store
        .append_verification(&id, &good, Decision::ReconciliationRequired)
        .unwrap();
    assert_eq!(ambiguous.decision, Decision::ConflictingEvidence);
    assert_eq!(ambiguous.original_decision, Some(Decision::BindingVerified));
    assert_eq!(
        ambiguous.original_receipt_digest,
        accepted.original_receipt_digest
    );
    drop(store);

    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE receipt_verification_registrations_v1 SET allowed_signers=x'00' WHERE verification_id=?1", [&id]).unwrap();
    let store = Store::open(&path).unwrap();
    assert!(matches!(
        store.verification_input(&id),
        Err(StoreError::DatabaseCorruption)
    ));
}

#[test]
fn missing_evidence_reflects_only_the_latest_snapshots_after_reopen() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let initial = store.register_verification(&input()).unwrap();
    assert_eq!(
        initial.missing_evidence,
        ["receipt", "binding", "signature"]
    );
    let id = initial.verification_id;
    let accepted = store
        .append_verification(&id, &evidence(), Decision::BindingVerified)
        .unwrap();
    assert!(accepted.missing_evidence.is_empty());

    let incomplete = VerificationEvidence {
        receipt: Some(Vec::new()),
        binding: None,
        signature: Some(Vec::new()),
    };
    let observed = store
        .append_verification(&id, &incomplete, Decision::RecoveryRequired)
        .unwrap();
    assert_eq!(observed.missing_evidence, ["receipt", "binding"]);
    assert_eq!(observed.original_decision, Some(Decision::BindingVerified));
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.inspect_verification(&id).unwrap(), observed);
    assert_eq!(
        store
            .append_verification(&id, &incomplete, Decision::RecoveryRequired)
            .unwrap(),
        observed
    );

    let malformed = VerificationEvidence {
        receipt: Some(vec![b'r']),
        binding: Some(Vec::new()),
        signature: None,
    };
    let observed = store
        .append_verification(&id, &malformed, Decision::InvalidBinding)
        .unwrap();
    assert_eq!(observed.missing_evidence, ["signature"]);
}

#[test]
fn handoff_queries_do_not_initialize_or_upgrade_storage() {
    use psyche_store::receipt_verification::{history, list};

    let (_root, path) = database();
    let unknown = format!("vfy_{}", "f".repeat(64));
    let check_empty = || {
        let page = list(&path, None, 100).unwrap();
        assert!(page.entries.is_empty());
        assert_eq!(page.next_after, None);
        assert!(matches!(
            history(&path, &unknown),
            Err(StoreError::VerificationNotFound)
        ));
    };
    check_empty();
    assert!(!path.parent().unwrap().exists());
    for invalid in [0, 101, u16::MAX] {
        assert!(matches!(
            list(&path, None, invalid),
            Err(StoreError::InvalidVerification)
        ));
    }
    assert!(matches!(
        list(&path, Some("bad"), 1),
        Err(StoreError::InvalidVerification)
    ));
    assert!(matches!(
        history(&path, "bad"),
        Err(StoreError::InvalidVerification)
    ));
    drop(Store::open(&path).unwrap());
    check_empty();
    let db = Connection::open(&path).unwrap();
    let objects: u32 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'receipt_verification_*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(objects, 0);
    let future = psyche_store::CURRENT_DATABASE_VERSION + 1;
    db.pragma_update(None, "user_version", future).unwrap();
    assert!(matches!(
        list(&path, None, 1),
        Err(StoreError::UnsupportedDatabaseVersion { found }) if found == future
    ));
    assert!(matches!(
        history(&path, &unknown),
        Err(StoreError::UnsupportedDatabaseVersion { found }) if found == future
    ));
    db.pragma_update(None, "user_version", 0).unwrap();
    assert!(matches!(
        list(&path, None, 1),
        Err(StoreError::DatabaseCorruption)
    ));
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap(),
        0
    );
}

#[test]
fn handoff_queries_refuse_uninitialized_files_and_preserve_them() {
    use psyche_store::receipt_verification::{history, list};

    let (_root, path) = database();
    let id = format!("vfy_{}", "0".repeat(64));
    psyche_store::prepare_data_dir(path.parent().unwrap()).unwrap();
    for bytes in [b"".as_slice(), b"not a SQLite file"] {
        std::fs::write(&path, bytes).unwrap();
        assert!(matches!(
            list(&path, None, 1),
            Err(StoreError::DatabaseCorruption | StoreError::DatabaseOperation)
        ));
        assert!(matches!(
            history(&path, &id),
            Err(StoreError::DatabaseCorruption | StoreError::DatabaseOperation)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn handoff_pages_resume_exclusively_in_id_order() {
    use psyche_store::receipt_verification::list;

    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let mut entries = Vec::new();
    for task in ["zulu", "echo", "alpha"] {
        let mut input = input();
        input.context = String::from_utf8(input.context)
            .unwrap()
            .replace("fixture-task", task)
            .into_bytes();
        let summary = store.register_verification(&input).unwrap();
        entries.push((input, summary));
    }
    entries.sort_by(|a, b| a.1.verification_id.cmp(&b.1.verification_id));
    // Read while the original writer still holds the WAL open.
    let page = list(&path, None, 2).unwrap();
    assert_eq!(page.entries, entries[..2]);
    let middle = entries[1].1.verification_id.as_str();
    assert_eq!(page.next_after.as_deref(), Some(middle));
    drop(store);
    let last = list(&path, Some(middle), 1).unwrap();
    assert_eq!(last.entries, entries[2..]);
    assert_eq!(last.next_after, None);
    let past = list(&path, Some(&entries[2].1.verification_id), 1).unwrap();
    assert!(past.entries.is_empty());
    assert_eq!(past.next_after, None);
}

#[test]
fn handoff_history_replays_raw_and_effective_decisions_and_checks_the_head() {
    use psyche_store::receipt_verification::{history, list};

    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let registration = input();
    let initial = store.register_verification(&registration).unwrap();
    let id = &initial.verification_id;
    let empty = history(&path, id).unwrap();
    assert_eq!(empty.input, registration);
    assert_eq!(empty.summary, initial);
    assert!(empty.observations.is_empty());
    let incomplete = VerificationEvidence {
        receipt: Some(Vec::new()),
        ..Default::default()
    };
    store
        .append_verification(id, &incomplete, Decision::RecoveryRequired)
        .unwrap();
    let mut original = evidence();
    let accepted = store
        .append_verification(id, &original, Decision::BindingVerified)
        .unwrap();
    // Identical retries do not manufacture history entries.
    store
        .append_verification(id, &original, Decision::BindingVerified)
        .unwrap();
    original.receipt = Some(b"conflicting receipt".to_vec());
    let quarantined = store
        .append_verification(id, &original, Decision::BindingVerified)
        .unwrap();
    drop(store);
    let reopened = history(&path, id).unwrap();
    assert_eq!(reopened.summary, quarantined);
    assert_eq!(
        reopened.summary.original_receipt_digest,
        accepted.original_receipt_digest
    );
    let events = reopened.observations;
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].sequence, 1);
    assert_eq!(
        events[0].missing_evidence,
        ["receipt", "binding", "signature"]
    );
    assert_eq!(
        events[0].receipt_digest,
        Some(Sha256Digest::from_raw_bytes(&[]))
    );
    assert_eq!(events[1].sequence, 2);
    assert_eq!(events[1].decision, Decision::BindingVerified);
    assert_eq!(events[1].receipt_digest, accepted.original_receipt_digest);
    assert_eq!(events[2].sequence, 3);
    assert_eq!(events[2].verifier_decision, Decision::BindingVerified);
    assert_eq!(events[2].decision, Decision::ConflictingEvidence);
    assert!(events[2].missing_evidence.is_empty());
    assert_eq!(
        events[2].receipt_digest,
        Some(Sha256Digest::from_raw_bytes(b"conflicting receipt"))
    );

    for mutation in [
        "UPDATE receipt_verification_observations_v1 SET verifier_code='future' WHERE sequence=1",
        "UPDATE receipt_verification_observations_v1 SET receipt=x'12' WHERE sequence=2",
        "UPDATE receipt_verification_observations_v1 SET effective_code='binding_verified' WHERE sequence=3",
        "DELETE FROM receipt_verification_observations_v1 WHERE sequence=3",
        "DELETE FROM receipt_verification_observations_v1 WHERE sequence=1",
        "UPDATE receipt_verification_registrations_v1 SET head_digest='truncated'",
        "UPDATE receipt_verification_registrations_v1 SET context=x'7b7d'",
    ] {
        let (_damaged_root, damaged) = database();
        psyche_store::prepare_data_dir(damaged.parent().unwrap()).unwrap();
        std::fs::copy(&path, &damaged).unwrap();
        let db = Connection::open(&damaged).unwrap();
        db.execute(mutation, []).unwrap();
        assert!(
            matches!(history(&damaged, id), Err(StoreError::DatabaseCorruption)),
            "{mutation}"
        );
        assert!(
            matches!(
                list(&damaged, None, 100),
                Err(StoreError::DatabaseCorruption)
            ),
            "{mutation}"
        );
    }
}

#[cfg(unix)]
#[test]
fn handoff_queries_validate_paths_and_preserve_permissions_and_durable_bytes() {
    use psyche_store::receipt_verification::{history, list};
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    let (root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let initial = store.register_verification(&input()).unwrap();
    let id = &initial.verification_id;
    drop(store);
    let original = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(list(&path, None, 1).unwrap().entries[0].1, initial);
    assert_eq!(history(&path, id).unwrap().summary, initial);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o400
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    let parent = path.parent().unwrap();
    let parent_link = root.path().join("parent-link");
    symlink(parent, &parent_link).unwrap();
    let db_link = parent.join("database-link");
    symlink(&path, &db_link).unwrap();
    for unsafe_path in [db_link, parent_link.join(path.file_name().unwrap())] {
        assert!(matches!(
            list(&unsafe_path, None, 1),
            Err(StoreError::InvalidDatabasePath)
        ));
        assert!(matches!(
            history(&unsafe_path, id),
            Err(StoreError::InvalidDatabasePath)
        ));
    }

    let journal = path.with_file_name("psyche.sqlite3-journal");
    symlink(&path, &journal).unwrap();
    assert!(matches!(
        list(&path, None, 1),
        Err(StoreError::InvalidDatabasePath)
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn handoff_queries_reject_unknown_or_partial_schema_and_damaged_handles() {
    use psyche_store::receipt_verification::{history, list};

    for mutation in [
        "DROP TABLE receipt_verification_observations_v1",
        "CREATE TABLE receipt_verification_v2 (value INTEGER) STRICT",
        "DROP TABLE audit_events",
        "UPDATE receipt_verification_registrations_v1 SET verification_id=''",
    ] {
        let (_root, path) = database();
        let mut store = Store::open(&path).unwrap();
        let id = store
            .register_verification(&input())
            .unwrap()
            .verification_id;
        let db = Connection::open(&path).unwrap();
        db.execute(mutation, []).unwrap();
        assert!(
            matches!(list(&path, None, 1), Err(StoreError::DatabaseCorruption)),
            "{mutation}"
        );
        if !mutation.starts_with("UPDATE") {
            assert!(
                matches!(history(&path, &id), Err(StoreError::DatabaseCorruption)),
                "{mutation}"
            );
        }
    }
}

#[test]
fn handoff_queries_distinguish_a_lost_registration_from_an_empty_ledger() {
    use psyche_store::receipt_verification::{history, list};

    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    store
        .append_verification(&id, &evidence(), Decision::BindingVerified)
        .unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF; DELETE FROM receipt_verification_registrations_v1",
    )
    .unwrap();
    assert!(matches!(
        history(&path, &id),
        Err(StoreError::DatabaseCorruption)
    ));
    assert!(matches!(
        list(&path, None, 1),
        Err(StoreError::DatabaseCorruption)
    ));
    db.execute("DELETE FROM receipt_verification_observations_v1", [])
        .unwrap();
    assert!(matches!(
        list(&path, None, 1),
        Err(StoreError::DatabaseCorruption)
    ));
    db.execute("DELETE FROM receipt_verification_requests_v1", [])
        .unwrap();
    assert!(list(&path, None, 1).unwrap().entries.is_empty());
    assert!(matches!(
        history(&path, &id),
        Err(StoreError::VerificationNotFound)
    ));
}

#[test]
fn receipt_schema_requires_one_complete_historical_or_canonical_form() {
    use psyche_store::receipt_verification::{history, list};

    const LF: &str = include_str!("../src/receipt_verification/schema.sql");
    assert!(!LF.contains('\r'));
    let crlf = LF.replace('\n', "\r\n");
    for schema in [LF, &crlf] {
        let (_root, path) = database();
        drop(Store::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(schema)
            .unwrap();
        let mut store = Store::open(&path).unwrap();
        let id = store
            .register_verification(&input())
            .unwrap()
            .verification_id;
        let accepted = store
            .append_verification(&id, &evidence(), Decision::BindingVerified)
            .unwrap();
        drop(store);
        assert_eq!(history(&path, &id).unwrap().summary, accepted);

        // An authentic schema cannot legitimize a damaged receipt.
        Connection::open(&path)
            .unwrap()
            .execute(
                "UPDATE receipt_verification_observations_v1 SET receipt=x'00'",
                [],
            )
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            history(&path, &id),
            Err(StoreError::DatabaseCorruption)
        ));
        assert!(matches!(
            list(&path, None, 1),
            Err(StoreError::DatabaseCorruption)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    let (first, remaining) = LF.split_once(';').unwrap();
    for invalid in [
        format!("{};{remaining}", first.replace('\n', "\r\n")),
        LF.replacen('\n', "\r\n", 1),
        crlf.replacen("\r\n", "\n", 1),
        LF.replace("sequence > 0", "sequence >= 0"),
        crlf.replace("sequence > 0", "sequence >= 0"),
    ] {
        let (_root, path) = database();
        drop(Store::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(&invalid)
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            Store::open(&path),
            Err(StoreError::DatabaseCorruption)
        ));
        assert!(matches!(
            list(&path, None, 1),
            Err(StoreError::DatabaseCorruption)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn historical_receipt_inspection_preserves_v1_and_corruption_blocks_upgrade() {
    let (_root, path) = database();
    let mut store = Store::open(&path).unwrap();
    let id = store
        .register_verification(&input())
        .unwrap()
        .verification_id;
    let original = store
        .append_verification(&id, &evidence(), Decision::BindingVerified)
        .unwrap();
    drop(store);

    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "ALTER TABLE transitions DROP COLUMN evidence_record_id;
         DELETE FROM schema_migrations WHERE version=2;
         PRAGMA user_version=1;",
    )
    .unwrap();
    drop(db);

    let (_, summary) = psyche_store::receipt_verification::inspect(&path, &id).unwrap();
    assert_eq!(summary, original);
    let db = Connection::open(&path).unwrap();
    let version = |db: &Connection| {
        db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap()
    };
    assert_eq!(version(&db), 1);
    db.execute("DELETE FROM receipt_verification_observations_v1", [])
        .unwrap();
    drop(db);

    assert!(matches!(
        Store::open(&path),
        Err(StoreError::DatabaseCorruption)
    ));
    let db = Connection::open(&path).unwrap();
    assert_eq!(version(&db), 1);
    assert_eq!(
        db.query_row("SELECT count(*) FROM schema_migrations", [], |row| row
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
}
