//! #87 item B: leases and revocations are written only through
//! `Store::admit_lease` and `Store::admit_lease_revocation`, which hold epochs
//! strictly monotonic per node, and `Store::verify_lease_presentation` checks
//! a presentation against stored history.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use psyche_core::contracts::lease::{
    Lease, LeaseDenial, LeasePresentation, LeaseRevocation, LeaseRevocationReason,
};
use psyche_core::contracts::{CanonicalDocument, RecordKind, SchemaKind, decode_document};
use psyche_core::digest::{canonical_bytes, digest};
use psyche_core::id::RecordId;
use psyche_store::{AdmissionDenial, AdmissionFinding, AdmissionOutcome, Store, StoreError};
use time::OffsetDateTime;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../psyche-core/tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn at(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).unwrap()
}

fn id(kind: RecordKind, n: u8) -> RecordId {
    RecordId::parse(
        kind,
        &format!("{}01J000000000000000000000{n:02}", kind.prefix()),
    )
    .unwrap()
}

/// The fixture: epoch 1, no predecessor, 10:00 to 11:00 on 1 September.
fn first() -> Lease {
    match decode_document(&fixture("lease.json")).unwrap() {
        CanonicalDocument::Lease(lease) => lease,
        other => panic!("{other:?}"),
    }
}

/// The fixture revocation of `first()` at its node and epoch.
fn revoke_first() -> LeaseRevocation {
    match decode_document(&fixture("lease-revocation.json")).unwrap() {
        CanonicalDocument::LeaseRevocation(revocation) => revocation,
        other => panic!("{other:?}"),
    }
}

fn renewal(previous: &Lease, n: u8, issued_at: &str) -> Lease {
    let issued = at(issued_at);
    Lease {
        lease_id: id(RecordKind::Lease, n),
        predecessor_lease_id: Some(previous.lease_id.clone()),
        epoch: previous.epoch + 1,
        issued_at: issued,
        expires_at: issued + time::Duration::hours(1),
        ..previous.clone()
    }
}

fn fresh(epoch: u64, n: u8, issued_at: &str) -> Lease {
    let issued = at(issued_at);
    Lease {
        lease_id: id(RecordKind::Lease, n),
        predecessor_lease_id: None,
        epoch,
        issued_at: issued,
        expires_at: issued + time::Duration::hours(1),
        ..first()
    }
}

fn revocation(lease: &Lease, n: u8) -> LeaseRevocation {
    LeaseRevocation {
        lease_revocation_id: id(RecordKind::LeaseRevocation, n),
        lease_id: lease.lease_id.clone(),
        node_id: lease.node_id.clone(),
        epoch: lease.epoch,
        reason: LeaseRevocationReason::Released,
        ..revoke_first()
    }
}

fn presentation(lease: &Lease, presented_at: &str) -> LeasePresentation {
    LeasePresentation {
        lease_id: lease.lease_id.clone(),
        holder_principal_id: lease.holder_principal_id.clone(),
        node_id: lease.node_id.clone(),
        policy_revision: lease.policy_revision.clone(),
        epoch: lease.epoch,
        capability: lease.capability.clone(),
        scope_digest: lease.scope_digest.clone(),
        presented_at: at(presented_at),
    }
}

fn database() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("private").join("psyche.sqlite3");
    (root, path)
}

fn store() -> (Store, tempfile::TempDir, PathBuf) {
    let (root, path) = database();
    (Store::open(&path).unwrap(), root, path)
}

fn denied<T: std::fmt::Debug>(result: Result<T, StoreError>, kind: SchemaKind) -> AdmissionDenial {
    match result {
        Err(StoreError::AdmissionDenied {
            kind: found,
            reason,
            ..
        }) if found == kind => reason,
        other => panic!("expected a {kind:?} admission denial, got {other:?}"),
    }
}

fn lease_denial(result: Result<AdmissionOutcome, StoreError>) -> AdmissionDenial {
    denied(result, SchemaKind::Lease)
}

fn count(store: &Store, kind: SchemaKind) -> u64 {
    store.count_records(kind).unwrap()
}

#[test]
fn a_renewal_chain_is_admitted_presented_and_survives_restart_and_prune() {
    let (mut store, _root, path) = store();
    let one = first();
    let two = renewal(&one, 2, "2026-09-01T10:50:00Z");
    assert_eq!(store.admit_lease(&one).unwrap(), AdmissionOutcome::Admitted);
    store
        .verify_lease_presentation(&presentation(&one, "2026-09-01T10:30:00Z"))
        .unwrap();
    assert_eq!(store.admit_lease(&two).unwrap(), AdmissionOutcome::Admitted);
    assert_eq!(
        store.admit_lease(&two).unwrap(),
        AdmissionOutcome::AlreadyPresent
    );
    drop(store);

    let mut store = Store::open(&path).unwrap();
    store.prune(at("2026-09-02T00:00:00Z")).unwrap();
    assert_eq!(count(&store, SchemaKind::Lease), 2);
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
    // After the renewal, the old epoch is stale on reconnect.
    assert_eq!(
        denied(
            store.verify_lease_presentation(&presentation(&one, "2026-09-01T10:55:00Z")),
            SchemaKind::Lease
        ),
        AdmissionDenial::Lease(LeaseDenial::Superseded)
    );
    store
        .verify_lease_presentation(&presentation(&two, "2026-09-01T11:00:00Z"))
        .unwrap();
    assert_eq!(
        store.load(SchemaKind::Lease, &two.lease_id).unwrap(),
        Some(CanonicalDocument::Lease(two))
    );
}

#[test]
fn the_generic_paths_refuse_leases_and_revocations() {
    let (mut store, _root, _path) = store();
    for (bytes, kind) in [
        (fixture("lease.json"), SchemaKind::Lease),
        (
            fixture("lease-revocation.json"),
            SchemaKind::LeaseRevocation,
        ),
    ] {
        assert_eq!(
            denied(store.ingest(&bytes), kind),
            AdmissionDenial::KindRequiresAdmission
        );
        let document = decode_document(&bytes).unwrap();
        assert_eq!(
            denied(store.insert(&document), kind),
            AdmissionDenial::KindRequiresAdmission
        );
        assert_eq!(count(&store, kind), 0);
    }
}

#[test]
fn a_fresh_epoch_preserves_the_unrevoked_lease_interval() {
    let (mut store, _root, path) = store();
    let original = first();
    store.admit_lease(&original).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let earlier = fresh(2, 2, "2026-09-01T09:30:00Z");
    assert_eq!(
        lease_denial(store.admit_lease(&earlier)),
        AdmissionDenial::LeaseLiveOnNode
    );
    assert_eq!(count(&store, SchemaKind::Lease), 1);
    assert!(store.audit_admission().unwrap().is_empty());

    let next = fresh(2, 3, "2026-09-01T11:00:00Z");
    assert_eq!(
        store.admit_lease(&next).unwrap(),
        AdmissionOutcome::Admitted
    );
}

#[test]
fn epochs_are_strictly_monotonic_per_node() {
    let (mut store, _root, _path) = store();
    let one = first();
    // A fresh grant must start at epoch 1 on an empty node.
    assert_eq!(
        lease_denial(store.admit_lease(&fresh(2, 9, "2026-09-01T09:00:00Z"))),
        AdmissionDenial::LeaseEpochNotNext
    );
    store.admit_lease(&one).unwrap();
    // Same node and epoch under another identity.
    assert_eq!(
        lease_denial(store.admit_lease(&fresh(1, 3, "2026-09-01T12:00:00Z"))),
        AdmissionDenial::LeaseEpochConflict
    );
    // A fresh grant that skips an epoch.
    assert_eq!(
        lease_denial(store.admit_lease(&fresh(3, 4, "2026-09-01T12:00:00Z"))),
        AdmissionDenial::LeaseEpochNotNext
    );
    // A fresh grant while the first lease is live and unrevoked.
    assert_eq!(
        lease_denial(store.admit_lease(&fresh(2, 5, "2026-09-01T10:59:59Z"))),
        AdmissionDenial::LeaseLiveOnNode
    );
    // Once it has expired, a fresh grant at the next epoch is admitted.
    assert_eq!(
        store
            .admit_lease(&fresh(2, 6, "2026-09-01T11:00:00Z"))
            .unwrap(),
        AdmissionOutcome::Admitted
    );
    // Renewing the superseded first lease now collides or falls behind.
    assert_eq!(
        lease_denial(store.admit_lease(&renewal(&one, 7, "2026-09-01T10:50:00Z"))),
        AdmissionDenial::LeaseEpochConflict
    );
    assert_eq!(count(&store, SchemaKind::Lease), 2);
    // Another node keeps its own epochs.
    let other_node = Lease {
        lease_id: id(RecordKind::Lease, 8),
        node_id: id(RecordKind::GraphNode, 8),
        ..first()
    };
    assert_eq!(
        store.admit_lease(&other_node).unwrap(),
        AdmissionOutcome::Admitted
    );
}

#[test]
fn a_revoked_lease_frees_its_node_and_cannot_be_renewed_or_presented() {
    let (mut store, _root, _path) = store();
    let one = first();
    store.admit_lease(&one).unwrap();
    assert_eq!(
        store.admit_lease_revocation(&revoke_first()).unwrap(),
        AdmissionOutcome::Admitted
    );
    assert_eq!(
        store.admit_lease_revocation(&revoke_first()).unwrap(),
        AdmissionOutcome::AlreadyPresent
    );
    assert_eq!(
        denied(
            store.verify_lease_presentation(&presentation(&one, "2026-09-01T10:45:00Z")),
            SchemaKind::Lease
        ),
        AdmissionDenial::Lease(LeaseDenial::Revoked)
    );
    assert_eq!(
        lease_denial(store.admit_lease(&renewal(&one, 2, "2026-09-01T10:50:00Z"))),
        AdmissionDenial::Lease(LeaseDenial::Revoked)
    );
    // The node is free inside the old window because the lease was revoked.
    assert_eq!(
        store
            .admit_lease(&fresh(2, 3, "2026-09-01T10:40:00Z"))
            .unwrap(),
        AdmissionOutcome::Admitted
    );
}

#[test]
fn every_renewal_and_presentation_refusal_reaches_the_caller() {
    let (mut store, _root, _path) = store();
    let one = first();
    store.admit_lease(&one).unwrap();
    let wider = Lease {
        capability: "workspace_admin".into(),
        ..renewal(&one, 2, "2026-09-01T10:50:00Z")
    };
    let late = renewal(&one, 3, "2026-09-01T11:00:00Z");
    let missing = Lease {
        predecessor_lease_id: Some(id(RecordKind::Lease, 9)),
        ..renewal(&one, 4, "2026-09-01T10:50:00Z")
    };
    for (lease, expected) in [
        (
            wider,
            AdmissionDenial::Lease(LeaseDenial::CapabilityMismatch),
        ),
        (
            late,
            AdmissionDenial::Lease(LeaseDenial::RenewalOutsideWindow),
        ),
        (missing, AdmissionDenial::ReferenceMissing),
    ] {
        assert_eq!(lease_denial(store.admit_lease(&lease)), expected);
    }
    assert_eq!(count(&store, SchemaKind::Lease), 1);

    let mut stale_revision = presentation(&one, "2026-09-01T10:30:00Z");
    stale_revision.policy_revision = "policy-6".into();
    let mut wider_scope = presentation(&one, "2026-09-01T10:30:00Z");
    wider_scope.scope_digest = psyche_core::digest::Sha256Digest::parse(
        "sha256:9999999999999999999999999999999999999999999999999999999999999999",
    )
    .unwrap();
    let mut unknown = presentation(&one, "2026-09-01T10:30:00Z");
    unknown.lease_id = id(RecordKind::Lease, 9);
    for (presented, expected) in [
        (
            stale_revision,
            AdmissionDenial::Lease(LeaseDenial::StaleRevision),
        ),
        (
            wider_scope,
            AdmissionDenial::Lease(LeaseDenial::ScopeMismatch),
        ),
        (
            presentation(&one, "2026-09-01T11:00:00Z"),
            AdmissionDenial::Lease(LeaseDenial::Expired),
        ),
        (unknown, AdmissionDenial::ReferenceMissing),
    ] {
        assert_eq!(
            denied(
                store.verify_lease_presentation(&presented),
                SchemaKind::Lease
            ),
            expected
        );
    }
}

#[test]
fn a_revocation_must_match_its_lease_and_comes_once() {
    let (mut store, _root, _path) = store();
    let revocation_denial = |result| denied(result, SchemaKind::LeaseRevocation);
    assert_eq!(
        revocation_denial(store.admit_lease_revocation(&revoke_first())),
        AdmissionDenial::ReferenceMissing
    );
    store.admit_lease(&first()).unwrap();
    let wrong_epoch = LeaseRevocation {
        epoch: 2,
        ..revoke_first()
    };
    let wrong_node = LeaseRevocation {
        node_id: id(RecordKind::GraphNode, 9),
        ..revoke_first()
    };
    for wrong in [wrong_epoch, wrong_node] {
        assert_eq!(
            revocation_denial(store.admit_lease_revocation(&wrong)),
            AdmissionDenial::LeaseRevocationMismatch
        );
    }
    store.admit_lease_revocation(&revoke_first()).unwrap();
    assert_eq!(
        revocation_denial(store.admit_lease_revocation(&revocation(&first(), 2))),
        AdmissionDenial::LeaseAlreadyRevoked
    );
    assert_eq!(count(&store, SchemaKind::LeaseRevocation), 1);
}

#[test]
fn concurrent_grants_for_one_node_admit_exactly_one() {
    let (store, _root, path) = store();
    drop(store);
    let barrier = Arc::new(Barrier::new(2));
    let workers: Vec<_> = [first(), fresh(1, 2, "2026-09-01T10:00:00Z")]
        .into_iter()
        .map(|lease| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                barrier.wait();
                store.admit_lease(&lease)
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
            .map(lease_denial)
            .collect::<Vec<_>>(),
        vec![AdmissionDenial::LeaseEpochConflict]
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(count(&store, SchemaKind::Lease), 1);
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
}

fn write_unchecked(path: &Path, document: &CanonicalDocument, created_at: &str) {
    let (kind, id) = match document {
        CanonicalDocument::Lease(lease) => ("lease", lease.lease_id.as_str().to_owned()),
        CanonicalDocument::LeaseRevocation(revocation) => (
            "lease_revocation",
            revocation.lease_revocation_id.as_str().to_owned(),
        ),
        other => panic!("{other:?}"),
    };
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute(
            "INSERT INTO canonical_records
             (kind, record_id, schema_version, digest, canonical_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                kind,
                id,
                document.schema_version().to_string(),
                digest(document).unwrap().as_str(),
                canonical_bytes(document).unwrap(),
                created_at,
            ],
        )
        .unwrap();
}

#[test]
fn stored_lease_history_admission_would_refuse_is_reported_and_fails_closed() {
    let (store, _root, path) = store();
    drop(store);
    let one = first();
    let fork = fresh(1, 2, "2026-09-01T10:00:00Z");
    let inconsistent = LeaseRevocation {
        epoch: 7,
        ..revocation(&one, 3)
    };
    // Written out of the order admission would need, and with an older
    // created_at last, to show the audit follows insertion order.
    write_unchecked(
        &path,
        &CanonicalDocument::Lease(one.clone()),
        "2026-09-01T10:00:02Z",
    );
    write_unchecked(
        &path,
        &CanonicalDocument::Lease(fork.clone()),
        "2026-09-01T10:00:03Z",
    );
    write_unchecked(
        &path,
        &CanonicalDocument::LeaseRevocation(inconsistent.clone()),
        "2026-09-01T10:00:01Z",
    );

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.audit_admission().unwrap(),
        vec![
            AdmissionFinding {
                kind: SchemaKind::Lease,
                record_id: fork.lease_id.clone(),
                reason: AdmissionDenial::LeaseEpochConflict,
            },
            AdmissionFinding {
                kind: SchemaKind::LeaseRevocation,
                record_id: inconsistent.lease_revocation_id.clone(),
                reason: AdmissionDenial::LeaseRevocationMismatch,
            },
        ]
    );
    store.prune(at("2026-09-02T00:00:00Z")).unwrap();
    assert_eq!(count(&store, SchemaKind::Lease), 2);
    // The stored inconsistent revocation names the first lease, so the
    // presentation fails closed even though node and epoch disagree.
    assert_eq!(
        denied(
            store.verify_lease_presentation(&presentation(&one, "2026-09-01T10:30:00Z")),
            SchemaKind::Lease
        ),
        AdmissionDenial::Lease(LeaseDenial::Revoked)
    );
    // The stored inconsistent revocation already names the lease, so a
    // correct one is refused as a second revocation rather than stored.
    assert_eq!(
        denied(
            store.admit_lease_revocation(&revocation(&one, 4)),
            SchemaKind::LeaseRevocation
        ),
        AdmissionDenial::LeaseAlreadyRevoked
    );
}

#[test]
fn a_renewal_of_a_lease_that_is_no_longer_latest_is_superseded() {
    // Only reachable from stored history with an epoch gap, which an older
    // build could have written: epochs 1 (admitted) and 3 (unchecked).
    let (mut store, _root, path) = store();
    let one = first();
    store.admit_lease(&one).unwrap();
    drop(store);
    let three = fresh(3, 3, "2026-09-01T12:00:00Z");
    write_unchecked(
        &path,
        &CanonicalDocument::Lease(three),
        "2026-09-01T12:00:00Z",
    );
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        lease_denial(store.admit_lease(&renewal(&one, 2, "2026-09-01T10:50:00Z"))),
        AdmissionDenial::Lease(LeaseDenial::Superseded)
    );
    assert_eq!(count(&store, SchemaKind::Lease), 2);
}

#[test]
fn every_new_denial_code_is_spelled_once() {
    let codes = [
        AdmissionDenial::LeaseEpochConflict,
        AdmissionDenial::LeaseEpochNotNext,
        AdmissionDenial::LeaseLiveOnNode,
        AdmissionDenial::LeaseRevocationMismatch,
        AdmissionDenial::LeaseAlreadyRevoked,
    ]
    .map(AdmissionDenial::as_str);
    assert_eq!(
        codes,
        [
            "lease_epoch_conflict",
            "lease_epoch_not_next",
            "lease_live_on_node",
            "lease_revocation_mismatch",
            "lease_already_revoked",
        ]
    );
    assert_eq!(
        AdmissionDenial::Lease(LeaseDenial::Superseded).as_str(),
        "lease_superseded"
    );
}
