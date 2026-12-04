//! Experimental row 6 records (#11): `psyche.lease.v1`,
//! `psyche.lease_revocation.v1` and the pure presentation and renewal checks.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use psyche_core::contracts::lease::{
    Lease, LeaseDenial, LeasePresentation, LeaseRevocation, LeaseRevocationReason,
    verify_lease_presentation, verify_lease_renewal,
};
use psyche_core::contracts::{
    CanonicalDocument, ContractError, RecordKind, SchemaKind, decode_document,
};
use psyche_core::digest::{Sha256Digest, canonical_bytes};
use psyche_core::id::RecordId;
use serde_json::{Value, json};
use time::OffsetDateTime;

const LEASE: &str = "lease.json";
const REVOCATION: &str = "lease-revocation.json";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn mutate(name: &str, f: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(&fixture(name)).unwrap();
    f(value.as_object_mut().unwrap());
    serde_json::to_vec(&value).unwrap()
}

fn timestamp(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).unwrap()
}

fn id(kind: RecordKind, ulid: &str) -> RecordId {
    RecordId::parse(kind, &format!("{}{ulid}", kind.prefix())).unwrap()
}

fn lease() -> Lease {
    match decode_document(&fixture(LEASE)).unwrap() {
        CanonicalDocument::Lease(v) => v,
        other => panic!("{other:?}"),
    }
}

fn revocation() -> LeaseRevocation {
    match decode_document(&fixture(REVOCATION)).unwrap() {
        CanonicalDocument::LeaseRevocation(v) => v,
        other => panic!("{other:?}"),
    }
}

/// The fixture lease, presented exactly, halfway through its window.
fn presentation(lease: &Lease) -> LeasePresentation {
    LeasePresentation {
        lease_id: lease.lease_id.clone(),
        holder_principal_id: lease.holder_principal_id.clone(),
        node_id: lease.node_id.clone(),
        policy_revision: lease.policy_revision.clone(),
        epoch: lease.epoch,
        capability: lease.capability.clone(),
        scope_digest: lease.scope_digest.clone(),
        presented_at: timestamp("2026-09-01T10:30:00Z"),
    }
}

/// A renewal of the fixture lease at the next epoch.
fn renewal(previous: &Lease) -> Lease {
    Lease {
        lease_id: id(RecordKind::Lease, "01BX5ZZKBKACTAV9WEVGEMMVRZ"),
        predecessor_lease_id: Some(previous.lease_id.clone()),
        epoch: previous.epoch + 1,
        policy_revision: "policy-8".into(),
        issued_at: timestamp("2026-09-01T10:50:00Z"),
        expires_at: timestamp("2026-09-01T11:50:00Z"),
        ..previous.clone()
    }
}

fn other_digest() -> Sha256Digest {
    Sha256Digest::parse(&format!("sha256:{}", "a".repeat(64))).unwrap()
}

#[test]
fn fixtures_decode_round_trip_and_carry_their_prefixes() {
    for (name, kind) in [
        (LEASE, RecordKind::Lease),
        (REVOCATION, RecordKind::LeaseRevocation),
    ] {
        let bytes = fixture(name);
        let document = decode_document(&bytes).unwrap();
        assert_eq!(canonical_bytes(&document).unwrap(), bytes, "{name}");
        let record_id = document.persistable_record_id().unwrap();
        assert_eq!(record_id.kind(), kind, "{name}");
    }
    assert_eq!(RecordKind::Lease.prefix(), "lse_");
    assert_eq!(RecordKind::LeaseRevocation.prefix(), "lrv_");
    assert_eq!(SchemaKind::Lease.record_kind(), Some(RecordKind::Lease));
    assert_eq!(
        SchemaKind::LeaseRevocation.record_kind(),
        Some(RecordKind::LeaseRevocation)
    );
}

#[test]
fn every_reason_decodes_and_an_unknown_one_fails_closed() {
    for reason in LeaseRevocationReason::ALL {
        let bytes = mutate(REVOCATION, |o| {
            o.insert("reason".into(), reason.as_str().into());
        });
        match decode_document(&bytes).unwrap() {
            CanonicalDocument::LeaseRevocation(v) => assert_eq!(v.reason, reason),
            other => panic!("{other:?}"),
        }
    }
    for widened in ["expired", "fenced", "Released", ""] {
        let bytes = mutate(REVOCATION, |o| {
            o.insert("reason".into(), widened.into());
        });
        assert_eq!(
            decode_document(&bytes),
            Err(ContractError::UnknownEnumValue {
                schema: SchemaKind::LeaseRevocation,
                field: "reason",
            }),
            "{widened:?}"
        );
    }
}

#[test]
fn unknown_fields_missing_fields_and_other_majors_are_refused() {
    for (name, schema, optional) in [
        (LEASE, "lease", &["predecessor_lease_id"][..]),
        (REVOCATION, "lease_revocation", &[][..]),
    ] {
        let extra = mutate(name, |o| {
            o.insert("unknown_field".into(), true.into());
        });
        assert!(decode_document(&extra).is_err(), "{name}: unknown field");
        let keys: Vec<String> =
            serde_json::from_slice::<serde_json::Map<String, Value>>(&fixture(name))
                .unwrap()
                .keys()
                .cloned()
                .collect();
        for key in keys {
            let missing = mutate(name, |o| {
                o.remove(&key);
            });
            assert_eq!(
                decode_document(&missing).is_ok(),
                optional.contains(&key.as_str()),
                "{name}: without {key}"
            );
        }
        for major in ["v0", "v2"] {
            let bytes = mutate(name, |o| {
                o.insert(
                    "schema_version".into(),
                    format!("psyche.{schema}.{major}").into(),
                );
            });
            assert!(
                matches!(
                    decode_document(&bytes),
                    Err(ContractError::UnsupportedMajor { .. })
                ),
                "{name}: {major}"
            );
        }
    }
}

#[test]
fn within_record_rules_are_enforced() {
    let refused: [(&str, &str, Value); 12] = [
        (LEASE, "lease_id", json!("lrv_01ARZ3NDEKTSV4RRFFQ69G5FAV")),
        (
            LEASE,
            "predecessor_lease_id",
            json!("lse_01ARZ3NDEKTSV4RRFFQ69G5FAV"),
        ),
        (
            LEASE,
            "predecessor_lease_id",
            json!("lrv_01BX5ZZKBKACTAV9WEVGEMMVRZ"),
        ),
        (LEASE, "node_id", json!("grf_01C3F7YQ4R2M8N6P5K1J9H0GTS")),
        (LEASE, "epoch", json!(0)),
        (LEASE, "epoch", json!(9_007_199_254_740_992_u64)),
        (LEASE, "capability", json!("Workspace-Write")),
        (LEASE, "capability", json!("")),
        (LEASE, "expires_at", json!("2026-09-01T10:00:00Z")),
        (LEASE, "expires_at", json!("2026-09-01T09:59:59Z")),
        (
            REVOCATION,
            "lease_id",
            json!("lrv_01ARZ3NDEKTSV4RRFFQ69G5FAV"),
        ),
        (REVOCATION, "epoch", json!(0)),
    ];
    for (name, field, value) in refused {
        let bytes = mutate(name, |o| {
            o.insert(field.into(), value.clone());
        });
        assert!(decode_document(&bytes).is_err(), "{name}.{field} = {value}");
    }
    let accepted: [(&str, &str, Value); 4] = [
        (LEASE, "epoch", json!(9_007_199_254_740_991_u64)),
        (LEASE, "capability", json!("repo_read_2")),
        (LEASE, "expires_at", json!("2026-09-01T10:00:01Z")),
        (
            LEASE,
            "predecessor_lease_id",
            json!("lse_01BX5ZZKBKACTAV9WEVGEMMVRZ"),
        ),
    ];
    for (name, field, value) in accepted {
        let bytes = mutate(name, |o| {
            o.insert(field.into(), value.clone());
        });
        assert!(decode_document(&bytes).is_ok(), "{name}.{field} = {value}");
    }
}

#[test]
fn an_exact_presentation_inside_the_window_is_covered() {
    let lease = lease();
    let at_issue = LeasePresentation {
        presented_at: lease.issued_at,
        ..presentation(&lease)
    };
    assert_eq!(
        verify_lease_presentation(
            &lease,
            &presentation(&lease),
            std::slice::from_ref(&lease),
            &[]
        ),
        Ok(())
    );
    assert_eq!(
        verify_lease_presentation(&lease, &at_issue, &[], &[]),
        Ok(())
    );
}

#[test]
fn a_stale_or_wider_presentation_after_reconnect_is_refused() {
    use LeaseDenial as D;
    let lease = lease();
    type Change = Box<dyn Fn(&mut LeasePresentation)>;
    let cases: Vec<(D, Change)> = vec![
        (
            D::LeaseMismatch,
            Box::new(|p| p.lease_id = id(RecordKind::Lease, "01BX5ZZKBKACTAV9WEVGEMMVRZ")),
        ),
        (
            D::HolderMismatch,
            Box::new(|p| p.holder_principal_id = "principal:build-host-2".into()),
        ),
        (
            D::NodeMismatch,
            Box::new(|p| p.node_id = id(RecordKind::GraphNode, "01ARZ3NDEKTSV4RRFFQ69G5FAV")),
        ),
        (
            D::StaleRevision,
            Box::new(|p| p.policy_revision = "policy-6".into()),
        ),
        (D::StaleEpoch, Box::new(|p| p.epoch = 0)),
        (D::StaleEpoch, Box::new(|p| p.epoch = 2)),
        (
            D::CapabilityMismatch,
            Box::new(|p| p.capability = "workspace_write_all".into()),
        ),
        (
            D::CapabilityMismatch,
            Box::new(|p| p.capability = "workspace_read".into()),
        ),
        (
            D::ScopeMismatch,
            Box::new(|p| p.scope_digest = other_digest()),
        ),
        (
            D::NotYetValid,
            Box::new(|p| p.presented_at = timestamp("2026-09-01T09:59:59Z")),
        ),
        (
            D::Expired,
            Box::new(|p| p.presented_at = timestamp("2026-09-01T11:00:00Z")),
        ),
    ];
    for (expected, change) in cases {
        let mut presented = presentation(&lease);
        change(&mut presented);
        assert_eq!(
            verify_lease_presentation(&lease, &presented, &[], &[]),
            Err(expected),
            "{}",
            expected.as_str()
        );
    }
}

#[test]
fn a_renewed_or_revoked_lease_can_no_longer_be_presented() {
    let lease = lease();
    let next = renewal(&lease);
    assert_eq!(
        verify_lease_presentation(
            &lease,
            &presentation(&lease),
            std::slice::from_ref(&next),
            &[]
        ),
        Err(LeaseDenial::Superseded)
    );
    // The renewal itself is presentable inside its own window.
    let mut renewed = presentation(&next);
    renewed.presented_at = timestamp("2026-09-01T11:10:00Z");
    assert_eq!(
        verify_lease_presentation(&next, &renewed, &[lease.clone(), next.clone()], &[]),
        Ok(())
    );
    assert_eq!(
        verify_lease_presentation(&lease, &presentation(&lease), &[], &[revocation()]),
        Err(LeaseDenial::Revoked)
    );
    // A revocation that names the lease fails closed even when its node or
    // epoch disagrees.
    let mut inconsistent = revocation();
    inconsistent.epoch = 9;
    inconsistent.node_id = id(RecordKind::GraphNode, "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    assert_eq!(
        verify_lease_presentation(&lease, &presentation(&lease), &[], &[inconsistent]),
        Err(LeaseDenial::Revoked)
    );
    // A lease for another node does not supersede this one.
    let mut elsewhere = next;
    elsewhere.node_id = id(RecordKind::GraphNode, "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    assert_eq!(
        verify_lease_presentation(&lease, &presentation(&lease), &[elsewhere], &[]),
        Ok(())
    );
}

#[test]
fn a_renewal_keeps_the_grant_and_takes_the_next_epoch() {
    use LeaseDenial as D;
    let previous = lease();
    assert_eq!(
        verify_lease_renewal(&previous, &renewal(&previous), &[]),
        Ok(())
    );
    type Change = Box<dyn Fn(&mut Lease)>;
    let cases: Vec<(D, Change)> = vec![
        (
            D::RenewalPredecessorMismatch,
            Box::new(|n| n.predecessor_lease_id = None),
        ),
        (
            D::RenewalPredecessorMismatch,
            Box::new(|n| {
                n.predecessor_lease_id = Some(id(RecordKind::Lease, "01C3F7YQ4R2M8N6P5K1J9H0GTS"));
            }),
        ),
        (
            D::HolderMismatch,
            Box::new(|n| n.holder_principal_id = "principal:build-host-2".into()),
        ),
        (
            D::NodeMismatch,
            Box::new(|n| n.node_id = id(RecordKind::GraphNode, "01ARZ3NDEKTSV4RRFFQ69G5FAV")),
        ),
        (
            D::CapabilityMismatch,
            Box::new(|n| n.capability = "workspace_admin".into()),
        ),
        (
            D::ScopeMismatch,
            Box::new(|n| n.scope_digest = other_digest()),
        ),
        (D::RenewalEpochNotNext, Box::new(|n| n.epoch = 1)),
        (D::RenewalEpochNotNext, Box::new(|n| n.epoch = 3)),
        (
            D::RenewalOutsideWindow,
            Box::new(|n| n.issued_at = timestamp("2026-09-01T11:00:00Z")),
        ),
        (
            D::RenewalOutsideWindow,
            Box::new(|n| n.issued_at = timestamp("2026-09-01T09:00:00Z")),
        ),
    ];
    for (expected, change) in cases {
        let mut next = renewal(&previous);
        change(&mut next);
        assert_eq!(
            verify_lease_renewal(&previous, &next, &[]),
            Err(expected),
            "{}",
            expected.as_str()
        );
    }
    assert_eq!(
        verify_lease_renewal(&previous, &renewal(&previous), &[revocation()]),
        Err(D::Revoked)
    );
    let mut at_max = previous.clone();
    at_max.epoch = u64::MAX;
    let mut overflow = renewal(&previous);
    overflow.epoch = 0;
    assert_eq!(
        verify_lease_renewal(&at_max, &overflow, &[]),
        Err(D::RenewalEpochNotNext)
    );
}

#[test]
fn the_vectors_are_a_renewal_and_its_revocation() {
    let read = |kind: &str| {
        decode_document(
            &std::fs::read(format!(
                "{}/tests/fixtures/vectors/psyche.{kind}.v1.json",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap(),
        )
        .unwrap()
    };
    let (CanonicalDocument::Lease(lease), CanonicalDocument::LeaseRevocation(revocation)) =
        (read("lease"), read("lease_revocation"))
    else {
        panic!("a row 6 vector decoded as another kind");
    };
    assert_eq!(revocation.lease_id, lease.lease_id);
    assert_eq!(revocation.node_id, lease.node_id);
    assert_eq!(revocation.epoch, lease.epoch);
    assert!(lease.predecessor_lease_id.is_some());
    let mut presented = presentation(&lease);
    presented.presented_at = timestamp("2026-08-01T00:06:00Z");
    assert_eq!(
        verify_lease_presentation(&lease, &presented, &[], &[]),
        Ok(())
    );
    assert_eq!(
        verify_lease_presentation(&lease, &presented, &[], &[revocation]),
        Err(LeaseDenial::Revoked)
    );
}

#[test]
fn refusal_spellings_are_distinct_reason_codes() {
    use LeaseDenial as D;
    let all = [
        D::LeaseMismatch,
        D::HolderMismatch,
        D::NodeMismatch,
        D::StaleRevision,
        D::StaleEpoch,
        D::Superseded,
        D::CapabilityMismatch,
        D::ScopeMismatch,
        D::NotYetValid,
        D::Expired,
        D::Revoked,
        D::RenewalPredecessorMismatch,
        D::RenewalEpochNotNext,
        D::RenewalOutsideWindow,
    ];
    let spellings: std::collections::BTreeSet<&str> = all.iter().map(|d| d.as_str()).collect();
    assert_eq!(spellings.len(), all.len());
    for spelling in spellings {
        assert!(spelling.starts_with("lease_"), "{spelling}");
        assert!(
            spelling
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_'),
            "{spelling}"
        );
    }
}
