//! The orchestration role catalog v1 reproduces the grants of the approved
//! `coven.psyche.two-lane-digest.v1` descriptor and of its v2 outcome profile,
//! which commits the same two grants (#127, M2).
//!
//! The descriptor stays the authority for the live profile. This test fails if
//! either side changes without the other, so the catalog can never describe a
//! wider or narrower grant than the pair actually commits.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use psyche_core::contracts::role::{RoleCatalog, RoleDefinition, ScopePolicy};
use psyche_coven::automation::pair::{Enrollment, OUTCOME_PROFILE, PROFILE, Workers};
use serde_json::{Value, json};

fn profile() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../profiles/orchestration-roles")
}

fn resolved() -> psyche_core::contracts::role::ResolvedCatalog {
    let read = |name: &str| std::fs::read(profile().join(name)).unwrap();
    let catalog = RoleCatalog::decode_canonical(&read("catalog.v1.json")).unwrap();
    let definitions: Vec<RoleDefinition> = ["roles/digest.v1.json", "roles/verifier.v1.json"]
        .into_iter()
        .map(|name| RoleDefinition::decode_canonical(&read(name)).unwrap())
        .collect();
    catalog.resolve(&definitions).unwrap()
}

fn workers() -> Workers {
    let enrollment = |id: &str, nibble: char| Enrollment {
        id: id.to_owned(),
        executable_digest: format!("sha256:{}", nibble.to_string().repeat(64)),
    };
    let workers = Workers {
        digest: enrollment("worker-digest", 'a'),
        verifier: enrollment("worker-verifier", 'b'),
    };
    workers.validate().unwrap();
    workers
}

/// The only external scope the descriptor commits for `signed_input_read`.
fn signed_input_scope() -> Value {
    json!([{"kind":"filesystem","root":"project","path":"psyche-input.txt","access":"read","recursive":false}])
}

#[test]
fn each_descriptor_worker_has_exactly_its_catalog_ceiling() {
    assert_eq!(workers().descriptor(), workers().descriptor_for(PROFILE));
    for profile in [PROFILE, OUTCOME_PROFILE] {
        descriptor_matches_catalog(profile);
    }
}

fn descriptor_matches_catalog(profile: &str) {
    let descriptor = workers().descriptor_for(profile);
    assert_eq!(descriptor["profile"], json!(profile));
    let catalog = resolved();
    let listed: Vec<&str> = catalog.keys().collect();
    let mut described = Vec::new();
    for worker in descriptor["workers"].as_array().unwrap() {
        let key = worker["role"].as_str().unwrap();
        described.push(key);
        let role = catalog
            .get(key)
            .unwrap_or_else(|| panic!("{key} not in catalog"));
        assert_eq!(
            worker["capabilities"],
            json!(role.grant_ceiling.capabilities),
            "{profile} {key} capabilities"
        );
        let scope = match role.grant_ceiling.scope {
            ScopePolicy::None => json!([]),
            ScopePolicy::SignedInputRead => signed_input_scope(),
        };
        assert_eq!(worker["scopes"], scope, "{profile} {key} scopes");
    }
    described.sort_unstable();
    assert_eq!(
        described, listed,
        "{profile}: one descriptor worker per catalog role"
    );
}

#[test]
fn each_role_takes_exactly_one_distinct_enrollment() {
    let catalog = resolved();
    for key in ["digest", "verifier"] {
        let role = catalog.get(key).unwrap();
        assert_eq!(
            (role.cardinality.min, role.cardinality.max),
            (1, 1),
            "{key}"
        );
    }
    assert_eq!(catalog.get("digest").unwrap().separated_from, ["verifier"]);
    assert_eq!(catalog.get("verifier").unwrap().separated_from, ["digest"]);
    let mut shared = workers();
    shared.verifier = shared.digest.clone();
    assert!(
        shared.validate().is_err(),
        "the pair refuses one enrollment for both roles"
    );
}

#[test]
fn the_verifier_depends_on_the_digest_worker() {
    let catalog = resolved();
    assert!(catalog.get("digest").unwrap().depends_on.is_empty());
    assert_eq!(catalog.get("verifier").unwrap().depends_on, ["digest"]);
}
