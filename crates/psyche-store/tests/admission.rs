//! #87 item A: approval consumptions are written only through
//! `Store::admit_approval_consumption`, which enforces consume-once and the
//! rest of `verify_approval_consumption` inside one `IMMEDIATE` transaction.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use psyche_core::contracts::approval::{ApprovalConsumption, ApprovalConsumptionDenial};
use psyche_core::contracts::{CanonicalDocument, RecordKind, SchemaKind, decode_document};
use psyche_core::digest::{canonical_bytes, digest};
use psyche_core::id::RecordId;
use psyche_store::{
    AdmissionDenial, AdmissionFinding, AdmissionOutcome, IngestOutcome, Store, StoreError,
};

const REQUEST: &str = "psyche.approval.v1.json";
const RESPONSE: &str = "psyche.approval_response.v1.json";
const CONSUMPTION: &str = "psyche.approval_consumption.v1.json";

fn vector(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../psyche-core/tests/fixtures/vectors")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

/// The vector with each `(from, to)` substring replaced exactly once.
fn variant(name: &str, edits: &[(&str, &str)]) -> Vec<u8> {
    let mut text = vector(name);
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{name}: {from}");
        text = text.replacen(from, to, 1);
    }
    text.into_bytes()
}

fn consumption(bytes: &[u8]) -> ApprovalConsumption {
    match decode_document(bytes).unwrap() {
        CanonicalDocument::ApprovalConsumption(consumption) => consumption,
        other => panic!("not a consumption: {other:?}"),
    }
}

fn first() -> ApprovalConsumption {
    consumption(vector(CONSUMPTION).as_bytes())
}

/// Another attempt consuming the same response.
fn second_attempt() -> ApprovalConsumption {
    consumption(&variant(
        CONSUMPTION,
        &[
            (
                "apc_01J00000000000000000000001",
                "apc_01J00000000000000000000002",
            ),
            (
                "att_01J00000000000000000000001",
                "att_01J00000000000000000000002",
            ),
        ],
    ))
}

fn cutoff() -> time::OffsetDateTime {
    time::OffsetDateTime::parse(
        "2026-08-06T00:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap()
}

fn database() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("private").join("psyche.sqlite3");
    (root, path)
}

/// A store holding the request and the approved response.
fn seeded() -> (Store, tempfile::TempDir, PathBuf) {
    let (root, path) = database();
    let mut store = Store::open(&path).unwrap();
    for name in [REQUEST, RESPONSE] {
        assert_eq!(
            store.ingest(vector(name).as_bytes()).unwrap(),
            IngestOutcome::Inserted
        );
    }
    (store, root, path)
}

fn denial(result: Result<AdmissionOutcome, StoreError>) -> AdmissionDenial {
    match result {
        Err(StoreError::AdmissionDenied {
            kind: SchemaKind::ApprovalConsumption,
            reason,
            ..
        }) => reason,
        other => panic!("expected an admission denial, got {other:?}"),
    }
}

fn consumptions(store: &Store) -> u64 {
    store
        .count_records(SchemaKind::ApprovalConsumption)
        .unwrap()
}

#[test]
fn the_vectors_admit_one_first_consumption_that_survives_restart_and_prune() {
    let (mut store, _root, path) = seeded();
    assert_eq!(
        store.admit_approval_consumption(&first()).unwrap(),
        AdmissionOutcome::Admitted
    );
    // Replaying the identical record writes nothing.
    assert_eq!(
        store.admit_approval_consumption(&first()).unwrap(),
        AdmissionOutcome::AlreadyPresent
    );
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let id = first().approval_consumption_id;
    assert_eq!(
        store
            .load_canonical_bytes(SchemaKind::ApprovalConsumption, &id)
            .unwrap(),
        Some(vector(CONSUMPTION).into_bytes())
    );
    store.prune(cutoff()).unwrap();
    assert_eq!(consumptions(&store), 1);
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
    // After the restart the approval is still consumed.
    assert_eq!(
        denial(store.admit_approval_consumption(&second_attempt())),
        AdmissionDenial::Approval(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    assert_eq!(consumptions(&store), 1);
}

#[test]
fn the_generic_paths_refuse_a_consumption_and_write_nothing() {
    let (mut store, _root, _path) = seeded();
    let bytes = vector(CONSUMPTION);
    let refused = |result: Result<(), StoreError>| match result {
        Err(StoreError::AdmissionDenied {
            kind: SchemaKind::ApprovalConsumption,
            record_id,
            reason: AdmissionDenial::KindRequiresAdmission,
        }) => assert_eq!(record_id, first().approval_consumption_id),
        other => panic!("expected kind_requires_admission, got {other:?}"),
    };
    refused(store.ingest(bytes.as_bytes()).map(|_| ()));
    refused(store.insert(&CanonicalDocument::ApprovalConsumption(first())));
    assert_eq!(consumptions(&store), 0);
    assert_eq!(
        AdmissionDenial::KindRequiresAdmission.as_str(),
        "admission_kind_requires_admission"
    );
    // The request and response kinds are not admitted kinds.
    assert_eq!(
        store.ingest(vector(RESPONSE).as_bytes()).unwrap(),
        IngestOutcome::AlreadyPresent
    );
}

#[test]
fn a_missing_request_or_response_is_refused_not_held() {
    let (mut store, _root, _path) = database_store();
    assert_eq!(
        denial(store.admit_approval_consumption(&first())),
        AdmissionDenial::ReferenceMissing
    );
    store.ingest(vector(RESPONSE).as_bytes()).unwrap();
    assert_eq!(
        denial(store.admit_approval_consumption(&first())),
        AdmissionDenial::ReferenceMissing
    );
    assert_eq!(consumptions(&store), 0);
    assert_eq!(
        AdmissionDenial::ReferenceMissing.as_str(),
        "admission_reference_missing"
    );
    // Once both references arrive, the same record is admitted.
    store.ingest(vector(REQUEST).as_bytes()).unwrap();
    assert_eq!(
        store.admit_approval_consumption(&first()).unwrap(),
        AdmissionOutcome::Admitted
    );
}

fn database_store() -> (Store, tempfile::TempDir, PathBuf) {
    let (root, path) = database();
    (Store::open(&path).unwrap(), root, path)
}

#[test]
fn an_approval_is_consumed_once_across_attempts_and_responses() {
    let (mut store, _root, _path) = seeded();
    store.admit_approval_consumption(&first()).unwrap();
    assert_eq!(
        denial(store.admit_approval_consumption(&second_attempt())),
        AdmissionDenial::Approval(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    // A second approved response to the same request cannot reopen it.
    store
        .ingest(&variant(
            RESPONSE,
            &[(
                "aps_01J00000000000000000000001",
                "aps_01J00000000000000000000002",
            )],
        ))
        .unwrap();
    let through_other_response = consumption(&variant(
        CONSUMPTION,
        &[
            (
                "apc_01J00000000000000000000001",
                "apc_01J00000000000000000000003",
            ),
            (
                "aps_01J00000000000000000000001",
                "aps_01J00000000000000000000002",
            ),
            (
                "att_01J00000000000000000000001",
                "att_01J00000000000000000000003",
            ),
        ],
    ));
    assert_eq!(
        denial(store.admit_approval_consumption(&through_other_response)),
        AdmissionDenial::Approval(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    // Reusing the identity with other content is a conflict, not a replay.
    let conflicting = consumption(&variant(
        CONSUMPTION,
        &[(
            "\"consumed_at\":\"2026-08-01T00:20:00Z\"",
            "\"consumed_at\":\"2026-08-01T00:21:00Z\"",
        )],
    ));
    assert!(matches!(
        store.admit_approval_consumption(&conflicting),
        Err(StoreError::RecordConflict {
            kind: SchemaKind::ApprovalConsumption,
            ..
        })
    ));
    assert_eq!(consumptions(&store), 1);
}

#[test]
fn every_verifier_refusal_reaches_the_caller_and_writes_nothing() {
    use ApprovalConsumptionDenial as D;
    let denied_response = variant(
        RESPONSE,
        &[("\"decision\":\"approved\"", "\"decision\":\"denied\"")],
    );
    let cases: [(&str, Vec<u8>, Vec<u8>, D); 4] = [
        (
            "not approved",
            denied_response,
            vector(CONSUMPTION).into_bytes(),
            D::NotApproved,
        ),
        (
            "action digest",
            vector(RESPONSE).into_bytes(),
            variant(
                CONSUMPTION,
                &[(
                    "\"consumed_action_digest\":\"sha256:4444",
                    "\"consumed_action_digest\":\"sha256:7777",
                )],
            ),
            D::ActionDigestMismatch,
        ),
        (
            "after expiry",
            vector(RESPONSE).into_bytes(),
            variant(
                CONSUMPTION,
                &[(
                    "\"consumed_at\":\"2026-08-01T00:20:00Z\"",
                    "\"consumed_at\":\"2026-08-01T00:30:01Z\"",
                )],
            ),
            D::ConsumedAfterExpiry,
        ),
        (
            "before response",
            vector(RESPONSE).into_bytes(),
            variant(
                CONSUMPTION,
                &[(
                    "\"consumed_at\":\"2026-08-01T00:20:00Z\"",
                    "\"consumed_at\":\"2026-08-01T00:09:59Z\"",
                )],
            ),
            D::ConsumedBeforeResponse,
        ),
    ];
    for (name, response, consumed, expected) in cases {
        let (mut store, _root, _path) = database_store();
        store.ingest(vector(REQUEST).as_bytes()).unwrap();
        store.ingest(&response).unwrap();
        assert_eq!(
            denial(store.admit_approval_consumption(&consumption(&consumed))),
            AdmissionDenial::Approval(expected),
            "{name}"
        );
        assert_eq!(consumptions(&store), 0, "{name}");
    }
}

#[test]
fn concurrent_writers_admit_exactly_one_consumption() {
    let (store, _root, path) = seeded();
    drop(store);
    let barrier = Arc::new(Barrier::new(2));
    let workers: Vec<_> = [first(), second_attempt()]
        .into_iter()
        .map(|consumption| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                barrier.wait();
                store.admit_approval_consumption(&consumption)
            })
        })
        .collect();
    let outcomes: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| matches!(o, Ok(AdmissionOutcome::Admitted)))
            .count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes
            .into_iter()
            .filter(|o| o.is_err())
            .map(denial)
            .collect::<Vec<_>>(),
        vec![AdmissionDenial::Approval(
            ApprovalConsumptionDenial::AlreadyConsumed
        )]
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(consumptions(&store), 1);
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
}

/// Writes a consumption row directly, as an older build could have, so the
/// audit and the fail-closed rule can be shown on real stored history.
fn write_unchecked(path: &Path, consumption: &ApprovalConsumption, created_at: &str) {
    let document = CanonicalDocument::ApprovalConsumption(consumption.clone());
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute(
            "INSERT INTO canonical_records
             (kind, record_id, schema_version, digest, canonical_json, created_at)
             VALUES ('approval_consumption', ?1, 'psyche.approval_consumption.v1', ?2, ?3, ?4)",
            rusqlite::params![
                consumption.approval_consumption_id.as_str(),
                digest(&document).unwrap().as_str(),
                canonical_bytes(&document).unwrap(),
                created_at,
            ],
        )
        .unwrap();
}

#[test]
fn stored_history_admission_would_refuse_is_reported_and_fails_closed() {
    let (store, _root, path) = seeded();
    drop(store);
    // Descending created_at: the audit follows insertion order, not the
    // stored timestamp text.
    write_unchecked(&path, &first(), "2026-08-01T00:20:03Z");
    write_unchecked(&path, &second_attempt(), "2026-08-01T00:20:02Z");
    let orphan = consumption(&variant(
        CONSUMPTION,
        &[
            (
                "apc_01J00000000000000000000001",
                "apc_01J00000000000000000000004",
            ),
            (
                "aps_01J00000000000000000000001",
                "aps_01J00000000000000000000009",
            ),
        ],
    ));
    write_unchecked(&path, &orphan, "2026-08-01T00:20:01Z");

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.audit_admission().unwrap(),
        vec![
            AdmissionFinding {
                kind: SchemaKind::ApprovalConsumption,
                record_id: second_attempt().approval_consumption_id,
                reason: AdmissionDenial::Approval(ApprovalConsumptionDenial::AlreadyConsumed),
            },
            AdmissionFinding {
                kind: SchemaKind::ApprovalConsumption,
                record_id: RecordId::parse(
                    RecordKind::ApprovalConsumption,
                    "apc_01J00000000000000000000004"
                )
                .unwrap(),
                reason: AdmissionDenial::ReferenceMissing,
            },
        ]
    );
    // Write-only rules: prune neither rejects nor repairs the history.
    store.prune(cutoff()).unwrap();
    assert_eq!(consumptions(&store), 3);
    // And every further consumption of the approval is refused.
    let third = consumption(&variant(
        CONSUMPTION,
        &[
            (
                "apc_01J00000000000000000000001",
                "apc_01J00000000000000000000005",
            ),
            (
                "att_01J00000000000000000000001",
                "att_01J00000000000000000000005",
            ),
        ],
    ));
    assert_eq!(
        denial(store.admit_approval_consumption(&third)),
        AdmissionDenial::Approval(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    assert_eq!(consumptions(&store), 3);
}

/// The owner module is optional, but its evidence must fence generic writers
/// even in builds without it. This target never enables that feature.
#[test]
fn owner_evidence_fences_generic_approval_writes_in_every_build() {
    let approval = first().approval_id;
    for (event, correlation) in [
        ("psyche.experimental.owner-store.v1", "any-domain"),
        ("psyche.experimental.owner-answer.v1", approval.as_str()),
    ] {
        for stored in 0..3 {
            let (mut store, _root, path) = database_store();
            for name in [REQUEST, RESPONSE].into_iter().take(stored) {
                store.ingest(vector(name).as_bytes()).unwrap();
            }
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute(
                    "INSERT INTO audit_events(event_code, correlation_id, public_details_json, created_at)
                     VALUES (?, ?, CAST('{}' AS BLOB), '2026-08-06T00:00:00Z')",
                    [event, correlation],
                )
                .unwrap();
            let (kind, refused) = match stored {
                0 => (
                    SchemaKind::Approval,
                    store.ingest(vector(REQUEST).as_bytes()).map(|_| ()),
                ),
                1 => (
                    SchemaKind::ApprovalResponse,
                    store.ingest(vector(RESPONSE).as_bytes()).map(|_| ()),
                ),
                _ => (
                    SchemaKind::ApprovalConsumption,
                    store.admit_approval_consumption(&first()).map(|_| ()),
                ),
            };
            assert!(
                matches!(
                    refused,
                    Err(StoreError::AdmissionDenied {
                        kind: denied,
                        reason: AdmissionDenial::KindRequiresAdmission,
                        ..
                    }) if denied == kind
                ),
                "{event} {kind:?}: {refused:?}"
            );
            assert_eq!(store.count_records(kind).unwrap(), 0);
        }
    }
}
