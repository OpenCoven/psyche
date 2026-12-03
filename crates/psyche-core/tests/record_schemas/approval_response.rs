//! `psyche.approval_response.v1`, experimental row 7 response record (#11
//! owner decision of 30 November 2026). Not in the first-profile kit.

use psyche_core::contracts::{ContractError, SchemaKind};
use serde_json::json;

use crate::schema_parity::{Case, Expect, Kind};

const KIND: Kind = Kind {
    name: "approval_response",
    schema: SchemaKind::ApprovalResponse,
    pinned_sha256: "4ebbcce3da515e44ee6dfe8e2db36e1941fa0df4ac73f66c545f97a85696a3f3",
    optional_members: &[],
    doc: "docs/protocol/RECORD-SCHEMAS.md",
    doc_sections: &[
        "parser-only-cases:common",
        "parser-only-cases:approval_response",
    ],
};

const DECISIONS: [&str; 4] = ["approved", "denied", "expired", "withdrawn"];

fn corpus() -> Vec<Case> {
    use Expect::Reject;
    let document = KIND.document();
    let unknown_decision = ContractError::UnknownEnumValue {
        schema: SchemaKind::ApprovalResponse,
        field: "decision",
    };
    let mut cases = KIND.standard_cases(&[]);
    cases.extend(KIND.id_cases(
        &["approval_response_id"],
        "aps_",
        "apr_",
        &document,
        &document,
    ));
    cases.extend(KIND.id_cases(&["approval_id"], "apr_", "aps_", &document, &document));
    cases.extend(KIND.id_cases(&["node_id"], "nod_", "grf_", &document, &document));
    cases.extend(KIND.bounded_string_cases(&["responder_principal_id"], 255, &document));
    cases.extend(KIND.digest_cases(&["approved_action_digest"], &document));
    cases.extend(KIND.digest_cases(&["scope_digest"], &document));
    cases.extend(KIND.digest_cases(&["authority_evidence_digest"], &document));
    cases.extend(KIND.timestamp_cases(&["responded_at"], &document));
    cases.extend([
        Case::new(
            "decision_as_single_key_object",
            KIND.as_single_key_object(&["decision"]),
            Expect::DecoderOnly,
        ),
        Case::new(
            "decision_widened",
            KIND.with("decision", json!("approved_with_conditions")),
            Reject(unknown_decision.clone()),
        ),
        Case::new(
            "decision_uppercase",
            KIND.with("decision", json!("APPROVED")),
            Reject(unknown_decision.clone()),
        ),
        Case::new(
            "decision_empty",
            KIND.with("decision", json!("")),
            Reject(unknown_decision),
        ),
        Case::new(
            "decision_null",
            KIND.with("decision", serde_json::Value::Null),
            Reject(document.clone()),
        ),
        Case::new(
            "decision_number",
            KIND.with("decision", json!(1)),
            Reject(document),
        ),
    ]);
    cases
}

parity_tests!(
    sweep: [
        (["approval_response_id"], true),
        (["approval_id"], true),
        (["node_id"], true),
        (["approved_action_digest"], true),
        (["scope_digest"], true),
        (["authority_evidence_digest"], true),
        (["responded_at"], false),
    ],
    min_sweep: 30_000
);

#[test]
fn the_decision_enum_matches_the_decoder() {
    KIND.check_enum(&["decision"], &DECISIONS);
}
