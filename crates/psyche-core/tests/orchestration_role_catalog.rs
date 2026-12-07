//! Experimental orchestration role catalog v1 (#127, M2).
//!
//! Pins the catalog and its two role files under `profiles/orchestration-roles/`
//! to their typed constructions and digest literals, and holds every
//! cross-role rule with a refused case. The two roles reproduce the approved
//! `coven.psyche.two-lane-digest.v1` pair. `psyche-coven` and `psyche-runtime`
//! hold them equal to that profile's descriptor and worker protocol.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use psyche_core::contracts::role::{
    CATALOG_SCHEMA_VERSION, Cardinality, CatalogEntry, CatalogError, EvidenceObligation,
    GrantCeiling, IndeterminateDisposition, RoleCatalog, RoleDefinition, RoleError, RoleInput,
    SCHEMA_VERSION, ScopePolicy,
};
use serde_json::{Value, json};

const REGENERATE_ENV: &str = "PSYCHE_REGENERATE_ROLE_VECTORS";
/// Reviewed digests of the canonical bytes of each generated file.
const PINNED: [(&str, &str); 3] = [
    (
        "catalog.v1.json",
        "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e",
    ),
    (
        "roles/digest.v1.json",
        "sha256:6028e104728f4943b004dc188c2aedee94fceb7172549c15b9c752cfcb4bf14a",
    ),
    (
        "roles/verifier.v1.json",
        "sha256:0bfd6d8eb3745125129d2ef983a9eae9b025c3327802e5207cf6433017ebab32",
    ),
];

fn profile() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../profiles/orchestration-roles")
}

fn digest_role() -> RoleDefinition {
    RoleDefinition {
        schema_version: SCHEMA_VERSION.to_owned(),
        key: "digest".to_owned(),
        version: 1,
        purpose: "Hash the exact signed input under its inherited bounded read grant.".to_owned(),
        grant_ceiling: GrantCeiling {
            capabilities: vec!["analysis.read".to_owned()],
            scope: ScopePolicy::SignedInputRead,
        },
        required_runtime_behaviors: vec![],
        inputs: vec![RoleInput::SignedInput],
        evidence_obligations: vec![
            EvidenceObligation::EntryAcknowledgement,
            EvidenceObligation::TerminalResult,
        ],
        depends_on: vec![],
        separated_from: vec!["verifier".to_owned()],
        cardinality: Cardinality { min: 1, max: 1 },
        indeterminate_disposition: IndeterminateDisposition::HoldForReconciliation,
    }
}

fn verifier_role() -> RoleDefinition {
    RoleDefinition {
        schema_version: SCHEMA_VERSION.to_owned(),
        key: "verifier".to_owned(),
        version: 1,
        purpose: "Recompute the digest independently and compare it with the retained digest."
            .to_owned(),
        grant_ceiling: GrantCeiling {
            capabilities: vec![],
            scope: ScopePolicy::None,
        },
        required_runtime_behaviors: vec![],
        inputs: vec![RoleInput::PredecessorResult, RoleInput::SignedInput],
        evidence_obligations: vec![
            EvidenceObligation::EntryAcknowledgement,
            EvidenceObligation::TerminalResult,
        ],
        depends_on: vec!["digest".to_owned()],
        separated_from: vec!["digest".to_owned()],
        cardinality: Cardinality { min: 1, max: 1 },
        indeterminate_disposition: IndeterminateDisposition::HoldForReconciliation,
    }
}

fn entry(role: &RoleDefinition) -> CatalogEntry {
    CatalogEntry {
        key: role.key.clone(),
        version: role.version,
        digest: role.digest().unwrap(),
    }
}

fn catalog_of(roles: &[RoleDefinition]) -> RoleCatalog {
    RoleCatalog {
        schema_version: CATALOG_SCHEMA_VERSION.to_owned(),
        catalog_version: 1,
        roles: roles.iter().map(entry).collect(),
    }
}

fn catalog() -> RoleCatalog {
    catalog_of(&[digest_role(), verifier_role()])
}

fn constructions() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("catalog.v1.json", catalog().canonical_bytes().unwrap()),
        (
            "roles/digest.v1.json",
            digest_role().canonical_bytes().unwrap(),
        ),
        (
            "roles/verifier.v1.json",
            verifier_role().canonical_bytes().unwrap(),
        ),
    ]
}

fn regenerate_requested() -> bool {
    match std::env::var(REGENERATE_ENV) {
        Ok(value) if value == "1" => true,
        Ok(value) => panic!("{REGENERATE_ENV} must be exactly 1, got {value:?}"),
        Err(std::env::VarError::NotPresent) => false,
        Err(error) => panic!("cannot read {REGENERATE_ENV}: {error}"),
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

#[test]
fn the_files_match_their_constructions_and_pinned_digests() {
    let mut written = Vec::new();
    if regenerate_requested() {
        for (name, bytes) in constructions() {
            let path = profile().join(name);
            if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &bytes).unwrap();
                written.push(format!(
                    "{name} ({} bytes, {})",
                    bytes.len(),
                    sha256(&bytes)
                ));
            }
        }
    }
    assert!(
        written.is_empty(),
        "regenerated {}; review them, re-pin PINNED and re-run without {REGENERATE_ENV}",
        written.join(", ")
    );
    for ((name, expected), (pinned_name, pinned)) in constructions().into_iter().zip(PINNED) {
        assert_eq!(name, pinned_name);
        let on_disk = std::fs::read(profile().join(name)).expect(name);
        assert_eq!(on_disk, expected, "{name} differs from its construction");
        assert_eq!(sha256(&on_disk), pinned, "{name} digest literal is stale");
    }
}

#[test]
fn the_pinned_files_resolve_into_the_two_lane_roles() {
    let catalog =
        RoleCatalog::decode_canonical(&std::fs::read(profile().join("catalog.v1.json")).unwrap())
            .unwrap();
    let definitions: Vec<RoleDefinition> = ["roles/digest.v1.json", "roles/verifier.v1.json"]
        .iter()
        .map(|name| {
            RoleDefinition::decode_canonical(&std::fs::read(profile().join(name)).unwrap()).unwrap()
        })
        .collect();
    let resolved = catalog.resolve(&definitions).unwrap();
    assert_eq!(resolved.get("digest"), Some(&digest_role()));
    assert_eq!(resolved.get("verifier"), Some(&verifier_role()));
    assert_eq!(resolved.get("reviewer"), None);
    assert_eq!(
        resolved.keys().collect::<Vec<_>>(),
        vec!["digest", "verifier"]
    );
    assert_eq!(resolved.catalog_digest(), &catalog.digest().unwrap());
}

#[test]
fn definitions_may_arrive_in_any_order() {
    assert!(catalog().resolve(&[verifier_role(), digest_role()]).is_ok());
}

#[test]
fn an_unknown_catalog_version_or_shape_is_refused() {
    let base = serde_json::to_value(catalog()).unwrap();
    let decode = |value: &Value| RoleCatalog::decode(&serde_json::to_vec(value).unwrap());
    let mut future = base.clone();
    future["schema_version"] = json!("psyche.experimental.orchestration_role_catalog.v2");
    future["extra"] = json!(1);
    assert_eq!(decode(&future), Err(CatalogError::UnsupportedVersion));
    let mut unknown = base.clone();
    unknown["owner"] = json!("x");
    assert_eq!(decode(&unknown), Err(CatalogError::Shape));
    let mut entry_unknown = base.clone();
    entry_unknown["roles"][0]["note"] = json!("x");
    assert_eq!(decode(&entry_unknown), Err(CatalogError::Shape));
    let mut positional = base.clone();
    positional["roles"][0] = json!(["digest", 1, "sha256:00"]);
    assert_eq!(decode(&positional), Err(CatalogError::Shape));
    let mut bad_digest = base.clone();
    bad_digest["roles"][0]["digest"] = json!("sha256:ABC");
    assert_eq!(decode(&bad_digest), Err(CatalogError::Shape));
    assert_eq!(
        RoleCatalog::decode(&serde_json::to_vec_pretty(&base).unwrap())
            .unwrap()
            .canonical_bytes()
            .unwrap(),
        catalog().canonical_bytes().unwrap()
    );
    assert_eq!(
        RoleCatalog::decode_canonical(&serde_json::to_vec_pretty(&base).unwrap()),
        Err(CatalogError::NonCanonical)
    );
}

#[test]
fn catalog_entries_are_strictly_ascending_unique_keys() {
    let field = |field| Err(CatalogError::Invalid { field });
    let mut c = catalog();
    c.catalog_version = 0;
    assert_eq!(c.validate(), field("catalog_version"));
    let mut c = catalog();
    c.roles.reverse();
    assert_eq!(c.validate(), field("roles"));
    let mut c = catalog();
    c.roles.push(c.roles[1].clone());
    assert_eq!(c.validate(), field("roles"));
    let mut c = catalog();
    let mut second_version = c.roles[1].clone();
    second_version.version = 2;
    c.roles.push(second_version);
    assert_eq!(c.validate(), field("roles"), "one version per key");
    let mut c = catalog();
    c.roles[0].key = "Digest".to_owned();
    assert_eq!(c.validate(), field("roles"));
    let mut c = catalog();
    c.roles[0].version = 0;
    assert_eq!(c.validate(), field("roles"));
    let mut c = catalog();
    c.roles.clear();
    assert_eq!(c.validate(), field("roles"));
}

#[test]
fn every_entry_needs_exactly_its_pinned_definition() {
    let c = catalog();
    assert_eq!(
        c.resolve(&[digest_role()]),
        Err(CatalogError::MissingDefinition {
            key: "verifier".to_owned()
        })
    );
    let mut changed = verifier_role();
    changed.purpose = "Same key and version, different bytes.".to_owned();
    assert_eq!(
        c.resolve(&[digest_role(), changed]),
        Err(CatalogError::DigestMismatch {
            key: "verifier".to_owned()
        })
    );
    let mut later = verifier_role();
    later.version = 2;
    assert_eq!(
        c.resolve(&[digest_role(), later]),
        Err(CatalogError::UnlistedDefinition {
            key: "verifier".to_owned()
        })
    );
    assert_eq!(
        c.resolve(&[digest_role(), verifier_role(), verifier_role()]),
        Err(CatalogError::UnlistedDefinition {
            key: "verifier".to_owned()
        })
    );
    let mut invalid = verifier_role();
    invalid.version = 0;
    assert_eq!(
        c.resolve(&[digest_role(), invalid]),
        Err(CatalogError::Definition(RoleError::Invalid {
            field: "version"
        }))
    );
}

#[test]
fn references_must_name_catalog_roles() {
    let mut orphan = verifier_role();
    orphan.depends_on = vec!["producer".to_owned()];
    orphan.separated_from = vec!["digest".to_owned()];
    let c = catalog_of(&[digest_role(), orphan.clone()]);
    assert_eq!(
        c.resolve(&[digest_role(), orphan]),
        Err(CatalogError::UnknownReference {
            key: "producer".to_owned()
        })
    );
    let mut stray = digest_role();
    stray.separated_from = vec!["reviewer".to_owned(), "verifier".to_owned()];
    let c = catalog_of(&[stray.clone(), verifier_role()]);
    assert_eq!(
        c.resolve(&[stray, verifier_role()]),
        Err(CatalogError::UnknownReference {
            key: "reviewer".to_owned()
        })
    );
}

#[test]
fn separation_of_duty_is_symmetric() {
    let mut one_sided = digest_role();
    one_sided.separated_from = vec![];
    let c = catalog_of(&[one_sided.clone(), verifier_role()]);
    assert_eq!(
        c.resolve(&[one_sided, verifier_role()]),
        Err(CatalogError::AsymmetricSeparation {
            key: "verifier".to_owned()
        })
    );
}

#[test]
fn dependencies_are_acyclic() {
    let mut looped = digest_role();
    looped.depends_on = vec!["verifier".to_owned()];
    looped.inputs = vec![RoleInput::PredecessorResult, RoleInput::SignedInput];
    let c = catalog_of(&[looped.clone(), verifier_role()]);
    assert_eq!(
        c.resolve(&[looped, verifier_role()]),
        Err(CatalogError::DependencyCycle {
            key: "digest".to_owned()
        })
    );
    let third = |key: &str, depends: &str| {
        let mut role = verifier_role();
        role.key = key.to_owned();
        role.depends_on = vec![depends.to_owned()];
        role.separated_from = vec![];
        role
    };
    let (a, b, c3) = (
        third("a_role", "c_role"),
        third("b_role", "a_role"),
        third("c_role", "b_role"),
    );
    let c = catalog_of(&[a.clone(), b.clone(), c3.clone()]);
    assert_eq!(
        c.resolve(&[a, b, c3]),
        Err(CatalogError::DependencyCycle {
            key: "a_role".to_owned()
        })
    );
}
