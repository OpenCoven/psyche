//! `psyche.lease.v1`, experimental row 6 lease record (#11 owner decision
//! of 30 November 2026). Not in the first-profile kit. Stale-epoch,
//! supersession, revocation and renewal are cross-record rules that
//! `lease_records.rs` covers.

use psyche_core::contracts::SchemaKind;
use serde_json::{Value, json};

use crate::schema_parity::{Case, Expect, Kind};

const KIND: Kind = Kind {
    name: "lease",
    schema: SchemaKind::Lease,
    pinned_sha256: "308a9822779bb5aee6dd6bc56c34ec2895f54281d4ee0e209168c35560219535",
    optional_members: &["predecessor_lease_id"],
    doc: "docs/protocol/RECORD-SCHEMAS.md",
    doc_sections: &["parser-only-cases:common", "parser-only-cases:lease"],
};

fn corpus() -> Vec<Case> {
    use Expect::{Accept, ParserOnly, Reject};
    let document = KIND.document();
    let mut cases = KIND.standard_cases(&[]);
    cases.extend(KIND.id_cases(&["lease_id"], "lse_", "lrv_", &document, &document));
    cases.extend(KIND.id_cases(
        &["predecessor_lease_id"],
        "lse_",
        "lrv_",
        &document,
        &document,
    ));
    cases.extend(KIND.id_cases(&["node_id"], "nod_", "grf_", &document, &document));
    cases.extend(KIND.bounded_string_cases(&["holder_principal_id"], 255, &document));
    cases.extend(KIND.bounded_string_cases(&["policy_revision"], 255, &document));
    cases.extend(KIND.integer_cases(&["epoch"], 1, 9_007_199_254_740_991, &document));
    cases.extend(KIND.digest_cases(&["scope_digest"], &document));
    cases.extend(KIND.timestamp_cases(&["issued_at"], &document));
    cases.extend(KIND.timestamp_cases(&["expires_at"], &document));
    cases.extend([
        Case::new(
            "predecessor_null",
            KIND.with("predecessor_lease_id", Value::Null),
            Accept,
        ),
        Case::new(
            "predecessor_absent",
            KIND.without("predecessor_lease_id"),
            Accept,
        ),
        Case::new(
            "predecessor_is_itself",
            KIND.with(
                "predecessor_lease_id",
                json!("lse_01J00000000000000000000002"),
            ),
            ParserOnly(document.clone()),
        ),
        Case::new(
            "expires_at_equals_issued_at",
            KIND.with("expires_at", json!("2026-07-31T12:00:00Z")),
            ParserOnly(document.clone()),
        ),
        Case::new(
            "expires_at_before_issued_at",
            KIND.with("expires_at", json!("2026-07-31T11:59:59Z")),
            ParserOnly(document.clone()),
        ),
        Case::new(
            "expires_at_one_second_after_issued_at",
            KIND.with("expires_at", json!("2026-07-31T12:00:01Z")),
            Accept,
        ),
        Case::new(
            "capability_longest",
            KIND.with("capability", json!("c".repeat(128))),
            Accept,
        ),
        Case::new(
            "capability_too_long",
            KIND.with("capability", json!("c".repeat(129))),
            Reject(document.clone()),
        ),
        Case::new(
            "capability_uppercase",
            KIND.with("capability", json!("Workspace_write")),
            Reject(document.clone()),
        ),
        Case::new(
            "capability_double_underscore",
            KIND.with("capability", json!("workspace__write")),
            Reject(document.clone()),
        ),
        Case::new(
            "capability_leading_digit",
            KIND.with("capability", json!("9workspace")),
            Reject(document.clone()),
        ),
        Case::new(
            "capability_empty",
            KIND.with("capability", json!("")),
            Reject(document.clone()),
        ),
        Case::new(
            "capability_number",
            KIND.with("capability", json!(7)),
            Reject(document),
        ),
    ]);
    cases
}

parity_tests!(
    sweep: [
        // A substitution can make the lease its own predecessor, which only
        // the decoder refuses (`predecessor_is_itself`).
        (["lease_id"], false),
        (["predecessor_lease_id"], false),
        (["node_id"], true),
        (["capability"], true),
        (["scope_digest"], true),
        (["issued_at"], false),
    ],
    min_sweep: 25_000
);
