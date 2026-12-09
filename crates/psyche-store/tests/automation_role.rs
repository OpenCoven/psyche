//! Durable binding of admitted orchestration role assignments (#127, M3b).
//!
//! Invariant 4: an execution keeps its original admitted set, and a rebind
//! returns it unchanged. Invariant 2: the store itself refuses one enrollment
//! for two separated roles, even when the resolver was skipped.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::{Path, PathBuf};

use psyche_core::contracts::role::assignment::{
    AdmittedAssignment, AdmittedAssignments, AssignmentProposal, FamiliarRestriction, GrantBound,
    ProposedAssignment, admit,
};
use psyche_core::contracts::role::{
    CATALOG_SCHEMA_VERSION, Cardinality, CatalogEntry, EvidenceObligation, GrantCeiling,
    IndeterminateDisposition, ResolvedCatalog, RoleCatalog, RoleDefinition, RoleInput,
    SCHEMA_VERSION, ScopePolicy,
};
use psyche_core::digest::Sha256Digest;
use psyche_store::automation::Error;
use psyche_store::automation::role::{self, MAX_ADMITTED_BYTES, MAX_EXECUTION_BYTES};

const DB: &str = "automation-role-host.sqlite3";

fn home() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    (home, dir)
}

fn definition(key: &str, other: &str, depends_on: &[&str]) -> RoleDefinition {
    let mut inputs = vec![RoleInput::SignedInput];
    if !depends_on.is_empty() {
        inputs.insert(0, RoleInput::PredecessorResult);
    }
    RoleDefinition {
        schema_version: SCHEMA_VERSION.to_owned(),
        key: key.to_owned(),
        version: 1,
        purpose: format!("Synthetic {key} role for the role-binding store tests."),
        grant_ceiling: GrantCeiling {
            capabilities: Vec::new(),
            scope: ScopePolicy::None,
        },
        required_runtime_behaviors: Vec::new(),
        inputs,
        evidence_obligations: vec![EvidenceObligation::TerminalResult],
        depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        separated_from: vec![other.to_owned()],
        cardinality: Cardinality { min: 1, max: 1 },
        indeterminate_disposition: IndeterminateDisposition::HoldForReconciliation,
    }
}

/// `producer` then `checker`, separated from each other.
fn catalog() -> ResolvedCatalog {
    let definitions = vec![
        definition("checker", "producer", &["producer"]),
        definition("producer", "checker", &[]),
    ];
    RoleCatalog {
        schema_version: CATALOG_SCHEMA_VERSION.to_owned(),
        catalog_version: 1,
        roles: definitions
            .iter()
            .map(|d| CatalogEntry {
                key: d.key.clone(),
                version: d.version,
                digest: d.digest().unwrap(),
            })
            .collect(),
    }
    .resolve(&definitions)
    .unwrap()
}

fn admitted(catalog: &ResolvedCatalog, producer: &str, checker: &str) -> AdmittedAssignments {
    let open = GrantBound {
        capabilities: Vec::new(),
        scope: ScopePolicy::None,
    };
    let assignment = |role: &str, enrollment: &str| ProposedAssignment {
        role: role.to_owned(),
        enrollment: enrollment.to_owned(),
        runtime_behaviors: Vec::new(),
        coven_grant: Some(open.clone()),
        delegation: Some(open.clone()),
        threads_decision: Some(open.clone()),
        familiar: Some(FamiliarRestriction::Unrestricted),
    };
    admit(
        catalog,
        &AssignmentProposal {
            catalog_digest: catalog.catalog_digest().clone(),
            assignments: vec![
                assignment("producer", producer),
                assignment("checker", checker),
            ],
        },
    )
    .unwrap()
}

type Mutation<'a> = Box<dyn Fn(&mut AdmittedAssignments) + 'a>;

fn conflict<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::Conflict)), "{result:?}");
}

fn storage<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::Storage)), "{result:?}");
}

#[test]
fn the_first_bind_commits_and_a_rebind_returns_the_original() {
    let (_home, dir) = home();
    let catalog = catalog();
    let set = admitted(&catalog, "worker-a", "worker-b");

    let first = role::bind(&dir, "exe-1", &set, &catalog).unwrap();
    assert!(first.first);
    assert_eq!(first.binding.execution, "exe-1");
    assert_eq!(&first.binding.catalog, catalog.catalog_digest());
    assert_eq!(first.binding.admitted, set.canonical_bytes().unwrap());
    assert_eq!(first.binding.digest, set.digest().unwrap());
    assert_eq!(
        first.binding.digest,
        Sha256Digest::from_raw_bytes(&first.binding.admitted)
    );

    let again = role::bind(&dir, "exe-1", &set, &catalog).unwrap();
    assert!(!again.first);
    assert_eq!(again.binding, first.binding);
    assert_eq!(role::lookup(&dir, "exe-1").unwrap(), Some(first.binding));
}

#[test]
fn a_changed_set_for_a_bound_execution_is_a_conflict() {
    let (_home, dir) = home();
    let catalog = catalog();
    let original = role::bind(
        &dir,
        "exe-1",
        &admitted(&catalog, "worker-a", "worker-b"),
        &catalog,
    )
    .unwrap()
    .binding;
    conflict(role::bind(
        &dir,
        "exe-1",
        &admitted(&catalog, "worker-b", "worker-a"),
        &catalog,
    ));
    assert_eq!(role::lookup(&dir, "exe-1").unwrap(), Some(original));
    // Another execution binds its own set.
    let other = role::bind(
        &dir,
        "exe-2",
        &admitted(&catalog, "worker-b", "worker-a"),
        &catalog,
    )
    .unwrap();
    assert!(other.first);
}

#[test]
fn lookup_never_creates_a_store() {
    let (_home, dir) = home();
    assert_eq!(role::lookup(&dir, "exe-1").unwrap(), None);
    assert!(!dir.join(DB).exists());
}

#[test]
fn binding_touches_only_the_role_host_database() {
    let (_home, dir) = home();
    let catalog = catalog();
    role::bind(
        &dir,
        "exe-1",
        &admitted(&catalog, "worker-a", "worker-b"),
        &catalog,
    )
    .unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".sqlite3"))
        .collect();
    names.sort();
    assert_eq!(names, [DB]);
}

#[test]
fn the_store_refuses_separated_roles_sharing_an_enrollment_without_the_resolver() {
    let (_home, dir) = home();
    let catalog = catalog();
    let mut set = admitted(&catalog, "worker-a", "worker-b");
    // Forge the set the resolver would have refused.
    for row in &mut set.assignments {
        row.enrollment = "worker-a".to_owned();
    }
    conflict(role::bind(&dir, "exe-1", &set, &catalog));
    // The refused transaction left nothing behind.
    assert_eq!(role::lookup(&dir, "exe-1").unwrap(), None);
    // A clean set still binds afterwards.
    assert!(
        role::bind(
            &dir,
            "exe-1",
            &admitted(&catalog, "worker-a", "worker-b"),
            &catalog
        )
        .unwrap()
        .first
    );
}

#[test]
fn a_set_that_does_not_match_its_catalog_is_refused() {
    let (_home, dir) = home();
    let catalog = catalog();
    let base = admitted(&catalog, "worker-a", "worker-b");
    let other = Sha256Digest::parse(&format!("sha256:{}", "a".repeat(64))).unwrap();
    let mutations: Vec<Mutation<'_>> = vec![
        Box::new(|s| s.schema_version = "psyche.experimental.role_assignment.v2".to_owned()),
        Box::new(|s| s.catalog_digest = other.clone()),
        Box::new(|s| s.assignments[0].role_version = 2),
        Box::new(|s| s.assignments[0].role_digest = other.clone()),
        Box::new(|s| s.assignments[0].role = "reviewer".to_owned()),
        Box::new(|s| s.assignments.clear()),
        Box::new(|s| {
            let copy: AdmittedAssignment = s.assignments[0].clone();
            s.assignments.push(copy);
        }),
    ];
    for (index, mutate) in mutations.iter().enumerate() {
        let mut set = base.clone();
        mutate(&mut set);
        let execution = format!("exe-{index}");
        conflict(role::bind(&dir, &execution, &set, &catalog));
        assert_eq!(role::lookup(&dir, &execution).unwrap(), None, "{index}");
    }
}

#[test]
fn a_malformed_execution_is_refused() {
    let (_home, dir) = home();
    let catalog = catalog();
    let set = admitted(&catalog, "worker-a", "worker-b");
    let long = "e".repeat(MAX_EXECUTION_BYTES + 1);
    for execution in ["", "exe 1", "exe\u{7}", "éxe", long.as_str()] {
        conflict(role::bind(&dir, execution, &set, &catalog));
        conflict(role::lookup(&dir, execution));
    }
    let longest = "e".repeat(MAX_EXECUTION_BYTES);
    role::bind(&dir, &longest, &set, &catalog).unwrap();
}

fn raw(dir: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.join(DB)).unwrap()
}

#[test]
fn a_tampered_set_is_corruption_never_a_binding() {
    let (_home, dir) = home();
    let catalog = catalog();
    let set = admitted(&catalog, "worker-a", "worker-b");
    role::bind(&dir, "exe-1", &set, &catalog).unwrap();
    raw(&dir)
        .execute(
            "UPDATE assignments SET admitted = CAST('{}' AS BLOB) WHERE execution='exe-1'",
            [],
        )
        .unwrap();
    storage(role::lookup(&dir, "exe-1"));
    storage(role::bind(&dir, "exe-1", &set, &catalog));
}

#[test]
fn an_oversized_stored_set_is_corruption_even_when_it_hashes_to_its_pin() {
    let (_home, dir) = home();
    let catalog = catalog();
    let set = admitted(&catalog, "worker-a", "worker-b");
    role::bind(&dir, "exe-1", &set, &catalog).unwrap();
    // The pin matches these bytes, so only the size bound can refuse them.
    let oversized = vec![b' '; MAX_ADMITTED_BYTES + 1];
    let pin = Sha256Digest::from_raw_bytes(&oversized);
    raw(&dir)
        .execute(
            "UPDATE assignments SET admitted = ?, digest = ? WHERE execution='exe-1'",
            rusqlite::params![oversized, pin.as_str()],
        )
        .unwrap();
    storage(role::lookup(&dir, "exe-1"));
    storage(role::bind(&dir, "exe-1", &set, &catalog));
}

#[test]
fn a_changed_schema_is_refused() {
    let (_home, dir) = home();
    let catalog = catalog();
    let set = admitted(&catalog, "worker-a", "worker-b");
    role::bind(&dir, "exe-1", &set, &catalog).unwrap();
    // Without the trigger, the store could no longer enforce separation.
    raw(&dir)
        .execute("DROP TRIGGER claims_separated", [])
        .unwrap();
    storage(role::lookup(&dir, "exe-1"));
    storage(role::bind(&dir, "exe-2", &set, &catalog));
}

#[test]
fn the_role_key_check_refuses_what_the_catalog_would() {
    let (_home, dir) = home();
    let catalog = catalog();
    role::bind(
        &dir,
        "exe-1",
        &admitted(&catalog, "worker-a", "worker-b"),
        &catalog,
    )
    .unwrap();
    let db = raw(&dir);
    for key in [
        "",
        "Producer",
        "1producer",
        "pro__ducer",
        "producer_",
        "pro-ducer",
        &"r".repeat(65),
    ] {
        assert!(
            db.execute(
                "INSERT INTO claims (execution,role,enrollment) VALUES ('exe-1',?,'worker-c')",
                [key],
            )
            .is_err(),
            "{key:?}"
        );
    }
    for key in ["reviewer", "role_2", &"r".repeat(64)] {
        db.execute(
            "INSERT INTO claims (execution,role,enrollment) VALUES ('exe-1',?,'worker-c')",
            [key],
        )
        .unwrap();
    }
}
