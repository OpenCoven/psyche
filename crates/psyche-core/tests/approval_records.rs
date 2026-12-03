//! Experimental row 7 records (#11): `psyche.approval_response.v1`,
//! `psyche.approval_consumption.v1` and the pure consume-once check.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use psyche_core::contracts::approval::{
    ApprovalConsumption, ApprovalConsumptionDenial, ApprovalDecision, ApprovalResponse,
    verify_approval_consumption,
};
use psyche_core::contracts::foundation::Approval;
use psyche_core::contracts::{
    CanonicalDocument, ContractError, RecordKind, SchemaKind, decode_document,
};
use psyche_core::digest::{Sha256Digest, canonical_bytes};
use psyche_core::id::RecordId;
use serde_json::Value;
use time::OffsetDateTime;

const RESPONSE: &str = "approval-response.json";
const CONSUMPTION: &str = "approval-consumption.json";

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

fn response() -> ApprovalResponse {
    match decode_document(&fixture(RESPONSE)).unwrap() {
        CanonicalDocument::ApprovalResponse(v) => v,
        other => panic!("{other:?}"),
    }
}

fn consumption() -> ApprovalConsumption {
    match decode_document(&fixture(CONSUMPTION)).unwrap() {
        CanonicalDocument::ApprovalConsumption(v) => v,
        other => panic!("{other:?}"),
    }
}

/// The request the two fixtures answer and consume.
fn request() -> Approval {
    let bytes = br#"{"approval_id":"apr_01ARZ3NDEKTSV4RRFFQ69G5FAV","decision":null,"expires_at":"2026-09-01T10:30:00Z","node_id":"nod_01C3F7YQ4R2M8N6P5K1J9H0GTS","requester_principal_id":"principal:requester-1","schema_version":"psyche.approval.v1"}"#;
    match decode_document(bytes).unwrap() {
        CanonicalDocument::Approval(v) => v,
        other => panic!("{other:?}"),
    }
}

fn id(kind: RecordKind, ulid: &str) -> RecordId {
    RecordId::parse(kind, &format!("{}{ulid}", kind.prefix())).unwrap()
}

fn other_digest() -> Sha256Digest {
    Sha256Digest::parse(&format!("sha256:{}", "a".repeat(64))).unwrap()
}

#[test]
fn fixtures_decode_round_trip_and_carry_their_prefixes() {
    for (name, kind) in [
        (RESPONSE, RecordKind::ApprovalResponse),
        (CONSUMPTION, RecordKind::ApprovalConsumption),
    ] {
        let bytes = fixture(name);
        let document = decode_document(&bytes).unwrap();
        assert_eq!(canonical_bytes(&document).unwrap(), bytes, "{name}");
        let record_id = document.persistable_record_id().unwrap();
        assert_eq!(record_id.kind(), kind, "{name}");
        assert!(record_id.as_str().starts_with(kind.prefix()), "{name}");
    }
    assert_eq!(RecordKind::ApprovalResponse.prefix(), "aps_");
    assert_eq!(RecordKind::ApprovalConsumption.prefix(), "apc_");
    assert_eq!(
        SchemaKind::ApprovalResponse.record_kind(),
        Some(RecordKind::ApprovalResponse)
    );
    assert_eq!(
        SchemaKind::ApprovalConsumption.record_kind(),
        Some(RecordKind::ApprovalConsumption)
    );
}

#[test]
fn every_decision_decodes_and_an_unknown_one_fails_closed() {
    for decision in ApprovalDecision::ALL {
        let bytes = mutate(RESPONSE, |o| {
            o.insert("decision".into(), decision.as_str().into());
        });
        match decode_document(&bytes).unwrap() {
            CanonicalDocument::ApprovalResponse(v) => assert_eq!(v.decision, decision),
            other => panic!("{other:?}"),
        }
    }
    for widened in ["approved_with_conditions", "Approved", "", "approve"] {
        let bytes = mutate(RESPONSE, |o| {
            o.insert("decision".into(), widened.into());
        });
        assert_eq!(
            decode_document(&bytes),
            Err(ContractError::UnknownEnumValue {
                schema: SchemaKind::ApprovalResponse,
                field: "decision",
            }),
            "{widened:?}"
        );
    }
    let null = mutate(RESPONSE, |o| {
        o.insert("decision".into(), Value::Null);
    });
    assert!(decode_document(&null).is_err());
}

#[test]
fn unknown_fields_missing_fields_and_other_majors_are_refused() {
    for name in [RESPONSE, CONSUMPTION] {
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
            assert!(decode_document(&missing).is_err(), "{name}: without {key}");
        }
        let schema = name.trim_end_matches(".json").replace('-', "_");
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
fn every_reference_requires_its_own_prefix() {
    let cases: [(&str, &str, &str); 7] = [
        (
            RESPONSE,
            "approval_response_id",
            "apr_01BX5ZZKBKACTAV9WEVGEMMVRZ",
        ),
        (RESPONSE, "approval_id", "aps_01ARZ3NDEKTSV4RRFFQ69G5FAV"),
        (RESPONSE, "node_id", "grf_01C3F7YQ4R2M8N6P5K1J9H0GTS"),
        (
            CONSUMPTION,
            "approval_consumption_id",
            "aps_01C3F7YQ4R2M8N6P5K1J9H0GTS",
        ),
        (
            CONSUMPTION,
            "approval_response_id",
            "apr_01BX5ZZKBKACTAV9WEVGEMMVRZ",
        ),
        (CONSUMPTION, "approval_id", "apc_01ARZ3NDEKTSV4RRFFQ69G5FAV"),
        (CONSUMPTION, "attempt_id", "req_01BX5ZZKBKACTAV9WEVGEMMVRZ"),
    ];
    for (name, field, value) in cases {
        let bytes = mutate(name, |o| {
            o.insert(field.into(), value.into());
        });
        assert!(decode_document(&bytes).is_err(), "{name}.{field} = {value}");
    }
}

#[test]
fn digests_timestamps_and_principals_are_bounded() {
    for (name, field) in [
        (RESPONSE, "approved_action_digest"),
        (RESPONSE, "scope_digest"),
        (RESPONSE, "authority_evidence_digest"),
        (CONSUMPTION, "consumed_action_digest"),
    ] {
        for bad in [
            "sha256:7777",
            "sha512:7777777777777777777777777777777777777777777777777777777777777777",
            "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            let bytes = mutate(name, |o| {
                o.insert(field.into(), bad.into());
            });
            assert!(decode_document(&bytes).is_err(), "{name}.{field} = {bad}");
        }
    }
    for (name, field) in [(RESPONSE, "responded_at"), (CONSUMPTION, "consumed_at")] {
        for bad in ["2026-09-01", "2026-13-01T10:05:00Z", "yesterday"] {
            let bytes = mutate(name, |o| {
                o.insert(field.into(), bad.into());
            });
            assert!(decode_document(&bytes).is_err(), "{name}.{field} = {bad}");
        }
    }
    for bad in [String::new(), "p".repeat(256)] {
        let bytes = mutate(RESPONSE, |o| {
            o.insert("responder_principal_id".into(), bad.clone().into());
        });
        assert!(decode_document(&bytes).is_err(), "{} bytes", bad.len());
    }
    let longest = mutate(RESPONSE, |o| {
        o.insert("responder_principal_id".into(), "p".repeat(255).into());
    });
    assert!(decode_document(&longest).is_ok());
}

#[test]
fn the_fixtures_are_one_valid_first_consumption() {
    assert_eq!(
        verify_approval_consumption(&request(), &response(), &consumption(), &[]),
        Ok(())
    );
}

#[test]
fn boundaries_at_expiry_and_at_the_response_are_inclusive() {
    let request = request();
    let mut response = response();
    response.responded_at = request.expires_at;
    let mut consumption = consumption();
    consumption.consumed_at = request.expires_at;
    assert_eq!(
        verify_approval_consumption(&request, &response, &consumption, &[]),
        Ok(())
    );
}

#[test]
fn each_disagreement_has_its_own_refusal() {
    use ApprovalConsumptionDenial as D;
    let request = request();
    type Case = (
        D,
        Box<dyn Fn(&mut ApprovalResponse, &mut ApprovalConsumption)>,
    );
    let cases: Vec<Case> = vec![
        (
            D::ResponseRequestMismatch,
            Box::new(|r, _| r.approval_id = id(RecordKind::Approval, "01BX5ZZKBKACTAV9WEVGEMMVRZ")),
        ),
        (
            D::NodeMismatch,
            Box::new(|r, _| r.node_id = id(RecordKind::GraphNode, "01ARZ3NDEKTSV4RRFFQ69G5FAV")),
        ),
        (
            D::ConsumptionCorrelationMismatch,
            Box::new(|_, c| {
                c.approval_response_id =
                    id(RecordKind::ApprovalResponse, "01ARZ3NDEKTSV4RRFFQ69G5FAV");
            }),
        ),
        (
            D::ConsumptionCorrelationMismatch,
            Box::new(|_, c| c.approval_id = id(RecordKind::Approval, "01C3F7YQ4R2M8N6P5K1J9H0GTS")),
        ),
        (
            D::NotApproved,
            Box::new(|r, _| r.decision = ApprovalDecision::Denied),
        ),
        (
            D::NotApproved,
            Box::new(|r, _| r.decision = ApprovalDecision::Expired),
        ),
        (
            D::NotApproved,
            Box::new(|r, _| r.decision = ApprovalDecision::Withdrawn),
        ),
        (
            D::RespondedAfterExpiry,
            Box::new(|r, c| {
                r.responded_at = timestamp("2026-09-01T10:30:01Z");
                c.consumed_at = timestamp("2026-09-01T10:30:02Z");
            }),
        ),
        (
            D::ConsumedBeforeResponse,
            Box::new(|_, c| c.consumed_at = timestamp("2026-09-01T10:04:59Z")),
        ),
        (
            D::ConsumedAfterExpiry,
            Box::new(|_, c| c.consumed_at = timestamp("2026-09-01T10:30:01Z")),
        ),
        (
            D::ActionDigestMismatch,
            Box::new(|_, c| c.consumed_action_digest = other_digest()),
        ),
    ];
    for (expected, change) in cases {
        let (mut response, mut consumption) = (response(), consumption());
        change(&mut response, &mut consumption);
        assert_eq!(
            verify_approval_consumption(&request, &response, &consumption, &[]),
            Err(expected),
            "{}",
            expected.as_str()
        );
    }
}

#[test]
fn an_approval_is_consumed_at_most_once() {
    let (request, response, first) = (request(), response(), consumption());
    // The same record replayed.
    assert_eq!(
        verify_approval_consumption(&request, &response, &first, std::slice::from_ref(&first)),
        Err(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    // A second consumption by another attempt, with its own ID.
    let mut second = first.clone();
    second.approval_consumption_id = id(
        RecordKind::ApprovalConsumption,
        "01ARZ3NDEKTSV4RRFFQ69G5FAV",
    );
    second.attempt_id = id(RecordKind::Attempt, "01C3F7YQ4R2M8N6P5K1J9H0GTS");
    assert_eq!(
        verify_approval_consumption(&request, &response, &second, std::slice::from_ref(&first)),
        Err(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    // A prior consumption of the same request through a different response.
    let mut via_other_response = first.clone();
    via_other_response.approval_response_id =
        id(RecordKind::ApprovalResponse, "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    assert_eq!(
        verify_approval_consumption(&request, &response, &second, &[via_other_response]),
        Err(ApprovalConsumptionDenial::AlreadyConsumed)
    );
    // An unrelated consumption does not block this one.
    let mut unrelated = first.clone();
    unrelated.approval_response_id = id(RecordKind::ApprovalResponse, "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    unrelated.approval_id = id(RecordKind::Approval, "01C3F7YQ4R2M8N6P5K1J9H0GTS");
    assert_eq!(
        verify_approval_consumption(&request, &response, &first, &[unrelated]),
        Ok(())
    );
}

#[test]
fn refusal_spellings_are_distinct_reason_codes() {
    use ApprovalConsumptionDenial as D;
    let all = [
        D::ResponseRequestMismatch,
        D::NodeMismatch,
        D::ConsumptionCorrelationMismatch,
        D::NotApproved,
        D::RespondedAfterExpiry,
        D::ConsumedBeforeResponse,
        D::ConsumedAfterExpiry,
        D::ActionDigestMismatch,
        D::AlreadyConsumed,
    ];
    let spellings: std::collections::BTreeSet<&str> = all.iter().map(|d| d.as_str()).collect();
    assert_eq!(spellings.len(), all.len());
    for spelling in spellings {
        assert!(spelling.starts_with("approval_"), "{spelling}");
        assert!(
            spelling
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_'),
            "{spelling}"
        );
    }
}

/// The #11 row 7 vectors are the one linked set in the vector directory: the
/// response and consumption answer and consume the approval vector.
#[test]
fn the_three_approval_vectors_form_one_valid_first_consumption() {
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
    let (
        CanonicalDocument::Approval(request),
        CanonicalDocument::ApprovalResponse(response),
        CanonicalDocument::ApprovalConsumption(consumption),
    ) = (
        read("approval"),
        read("approval_response"),
        read("approval_consumption"),
    )
    else {
        panic!("a row 7 vector decoded as another kind");
    };
    assert_eq!(
        verify_approval_consumption(&request, &response, &consumption, &[]),
        Ok(())
    );
    assert_eq!(
        verify_approval_consumption(
            &request,
            &response,
            &consumption,
            std::slice::from_ref(&consumption)
        ),
        Err(ApprovalConsumptionDenial::AlreadyConsumed)
    );
}
