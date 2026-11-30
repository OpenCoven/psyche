//! `psyche.lease_revocation.v1`, experimental row 6 revocation record (#11
//! owner decision of 30 November 2026). Not in the first-profile kit.

use psyche_core::contracts::{ContractError, SchemaKind};
use serde_json::json;

use crate::schema_parity::{Case, Expect, Kind};

const KIND: Kind = Kind {
    name: "lease_revocation",
    schema: SchemaKind::LeaseRevocation,
    pinned_sha256: "4986a10365e3a1a212f67561a54de4ed36070ace8e38587911583bf16f58665a",
    optional_members: &[],
    doc: "docs/protocol/RECORD-SCHEMAS.md",
    doc_sections: &[
        "parser-only-cases:common",
        "parser-only-cases:lease_revocation",
    ],
};

const REASONS: [&str; 4] = [
    "released",
    "superseded",
    "authority_revoked",
    "policy_changed",
];

fn corpus() -> Vec<Case> {
    use Expect::Reject;
    let document = KIND.document();
    let unknown_reason = ContractError::UnknownEnumValue {
        schema: SchemaKind::LeaseRevocation,
        field: "reason",
    };
    let mut cases = KIND.standard_cases(&[]);
    cases.extend(KIND.id_cases(
        &["lease_revocation_id"],
        "lrv_",
        "lse_",
        &document,
        &document,
    ));
    cases.extend(KIND.id_cases(&["lease_id"], "lse_", "lrv_", &document, &document));
    cases.extend(KIND.id_cases(&["node_id"], "nod_", "grf_", &document, &document));
    cases.extend(KIND.integer_cases(&["epoch"], 1, 9_007_199_254_740_991, &document));
    cases.extend(KIND.bounded_string_cases(&["revoked_by_principal_id"], 255, &document));
    cases.extend(KIND.timestamp_cases(&["revoked_at"], &document));
    cases.extend([
        Case::new(
            "reason_as_single_key_object",
            KIND.as_single_key_object(&["reason"]),
            Expect::DecoderOnly,
        ),
        Case::new(
            "reason_expired",
            KIND.with("reason", json!("expired")),
            Reject(unknown_reason.clone()),
        ),
        Case::new(
            "reason_fenced",
            KIND.with("reason", json!("fenced")),
            Reject(unknown_reason.clone()),
        ),
        Case::new(
            "reason_uppercase",
            KIND.with("reason", json!("RELEASED")),
            Reject(unknown_reason),
        ),
        Case::new(
            "reason_null",
            KIND.with("reason", serde_json::Value::Null),
            Reject(document.clone()),
        ),
        Case::new(
            "reason_number",
            KIND.with("reason", json!(1)),
            Reject(document),
        ),
    ]);
    cases
}

parity_tests!(
    sweep: [
        (["lease_revocation_id"], true),
        (["lease_id"], true),
        (["node_id"], true),
        (["revoked_at"], false),
    ],
    min_sweep: 14_000
);

#[test]
fn the_reason_enum_matches_the_decoder() {
    KIND.check_enum(&["reason"], &REASONS);
}
