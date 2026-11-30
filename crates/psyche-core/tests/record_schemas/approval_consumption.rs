//! `psyche.approval_consumption.v1`, experimental row 7 consumption record
//! (#11 owner decision of 30 November 2026). Not in the first-profile kit.
//! Consume-once is a cross-record rule that neither the schema nor the
//! decoder can state; `approval_records.rs` covers it.

use psyche_core::contracts::SchemaKind;

use crate::schema_parity::{Case, Kind};

const KIND: Kind = Kind {
    name: "approval_consumption",
    schema: SchemaKind::ApprovalConsumption,
    pinned_sha256: "50bf6ff11718787cb829d183563c17e8df9a12d78ed71be59c6e519d199a3df6",
    optional_members: &[],
    doc: "docs/protocol/RECORD-SCHEMAS.md",
    doc_sections: &[
        "parser-only-cases:common",
        "parser-only-cases:approval_consumption",
    ],
};

fn corpus() -> Vec<Case> {
    let document = KIND.document();
    let mut cases = KIND.standard_cases(&[]);
    cases.extend(KIND.id_cases(
        &["approval_consumption_id"],
        "apc_",
        "aps_",
        &document,
        &document,
    ));
    cases.extend(KIND.id_cases(
        &["approval_response_id"],
        "aps_",
        "apr_",
        &document,
        &document,
    ));
    cases.extend(KIND.id_cases(&["approval_id"], "apr_", "apc_", &document, &document));
    cases.extend(KIND.id_cases(&["attempt_id"], "att_", "apc_", &document, &document));
    cases.extend(KIND.digest_cases(&["consumed_action_digest"], &document));
    cases.extend(KIND.timestamp_cases(&["consumed_at"], &document));
    cases
}

parity_tests!(
    sweep: [
        (["approval_consumption_id"], true),
        (["approval_response_id"], true),
        (["approval_id"], true),
        (["attempt_id"], true),
        (["consumed_action_digest"], true),
        (["consumed_at"], false),
    ],
    min_sweep: 25_000
);
