//! The orchestration role catalog v1 reproduces the input contract of the
//! two installed pair workers (#127, M2).
//!
//! `pair_worker` stays the authority for the worker protocol. A role whose
//! catalog inputs include `predecessor_result` is exactly the worker that
//! requires the retained predecessor digest; the other refuses one. This holds
//! for the original frame and for the versioned outcome frame, where the
//! verifier also receives the signed expectation as part of its signed input.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use psyche_core::contracts::role::{RoleCatalog, RoleDefinition, RoleInput};
use psyche_runtime::automation::pair_worker::{
    Disposition, Input, OUTCOME_PROFILE, Outcome, Output, Role, validate, validate_outcome,
};
use sha2::{Digest as _, Sha256};

fn profile() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../profiles/orchestration-roles")
}

fn catalog_role(key: &str) -> RoleDefinition {
    let read = |name: &str| std::fs::read(profile().join(name)).unwrap();
    let catalog = RoleCatalog::decode_canonical(&read("catalog.v1.json")).unwrap();
    let definitions: Vec<RoleDefinition> = ["roles/digest.v1.json", "roles/verifier.v1.json"]
        .into_iter()
        .map(|name| RoleDefinition::decode_canonical(&read(name)).unwrap())
        .collect();
    catalog
        .resolve(&definitions)
        .unwrap()
        .get(key)
        .unwrap()
        .clone()
}

fn sha(text: &str) -> String {
    let hex: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// Whether the installed worker accepts its frame with or without a predecessor,
/// under the original frame or the versioned outcome frame.
fn accepts(role: Role, with_predecessor: bool, versioned: bool) -> bool {
    let text = "signed input".to_owned();
    let observed = sha(&text);
    let assignment_digest = sha("assignment");
    let predecessor_digest = with_predecessor.then(|| observed.clone());
    // The signed expectation goes to the verifier only, whatever its other inputs.
    let expected_digest = (versioned && role == Role::Verifier).then(|| observed.clone());
    let input = Input {
        assignment_digest: assignment_digest.clone(),
        text,
        predecessor_digest: predecessor_digest.clone(),
        outcome_profile: versioned.then(|| OUTCOME_PROFILE.to_owned()),
        expected_digest,
    };
    if versioned {
        let outcome = Outcome {
            profile: OUTCOME_PROFILE.to_owned(),
            outcome: Disposition::Succeeded,
            role,
            assignment_digest,
            output_digest: Some(observed),
            predecessor_digest,
            failure: None,
        };
        return validate_outcome(role, &input, &outcome).is_ok();
    }
    let output = Output {
        role,
        assignment_digest,
        output_digest: observed,
        predecessor_digest,
    };
    validate(role, &input, &output).is_ok()
}

#[test]
fn catalog_keys_are_the_worker_role_spellings() {
    for (role, key) in [(Role::Digest, "digest"), (Role::Verifier, "verifier")] {
        assert_eq!(serde_json::to_value(role).unwrap(), serde_json::json!(key));
        assert_eq!(catalog_role(key).key, key);
    }
}

#[test]
fn predecessor_input_matches_what_each_worker_requires() {
    for (role, key) in [(Role::Digest, "digest"), (Role::Verifier, "verifier")] {
        let definition = catalog_role(key);
        assert!(definition.inputs.contains(&RoleInput::SignedInput), "{key}");
        let needs_predecessor = definition.inputs.contains(&RoleInput::PredecessorResult);
        for versioned in [false, true] {
            assert!(
                accepts(role, needs_predecessor, versioned),
                "{key} refuses its catalog inputs (versioned: {versioned})"
            );
            assert!(
                !accepts(role, !needs_predecessor, versioned),
                "{key} accepts inputs its catalog role does not declare (versioned: {versioned})"
            );
        }
    }
}
