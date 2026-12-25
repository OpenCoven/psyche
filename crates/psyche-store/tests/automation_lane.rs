//! Lane evidence for the working roles of a bound role-catalog execution (#157).
//!
//! The store enforces separation of duty and the dependency on a retained
//! predecessor result itself. A lane is claimed only under the execution's
//! original binding, exactly once, and an unresolved lane is never re-entered.
#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use psyche_core::contracts::role::assignment::{
    AdmittedAssignments, AssignmentProposal, FamiliarRestriction, GrantBound, ProposedAssignment,
    admit,
};
use psyche_core::contracts::role::{ResolvedCatalog, RoleCatalog, RoleDefinition, ScopePolicy};
use psyche_store::automation::lane::{self, Admission, Lane};
use psyche_store::automation::{self, Association, Error, role};

const DB: &str = "automation-lane-host.sqlite3";
const IMPLEMENTER: Lane<'static> = Lane {
    role: "implementer",
    enrollment: b"signed implementer enrollment",
};
const REVIEWER: Lane<'static> = Lane {
    role: "reviewer",
    enrollment: b"signed reviewer enrollment",
};

fn home() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    (home, dir)
}

fn profile(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profiles/orchestration-roles")
            .join(name),
    )
    .unwrap()
}

/// The pinned catalog v2: `implementer`, then `reviewer`, separated from each other.
fn catalog() -> ResolvedCatalog {
    let definitions: Vec<RoleDefinition> = ["roles/implementer.v1.json", "roles/reviewer.v1.json"]
        .iter()
        .map(|name| RoleDefinition::decode_canonical(&profile(name)).unwrap())
        .collect();
    RoleCatalog::decode_canonical(&profile("catalog.v2.json"))
        .unwrap()
        .resolve(&definitions)
        .unwrap()
}

fn admitted(catalog: &ResolvedCatalog, implementer: &str, reviewer: &str) -> AdmittedAssignments {
    let read = GrantBound {
        capabilities: vec!["analysis.read".to_owned()],
        scope: ScopePolicy::SignedInputRead,
    };
    // Coven grants each worker exactly its role's ceiling, as the signed descriptor does.
    let assignment = |role: &str, enrollment: &str| ProposedAssignment {
        role: role.to_owned(),
        enrollment: enrollment.to_owned(),
        runtime_behaviors: Vec::new(),
        coven_grant: catalog.get(role).map(|definition| GrantBound {
            capabilities: definition.grant_ceiling.capabilities.clone(),
            scope: definition.grant_ceiling.scope,
        }),
        delegation: Some(read.clone()),
        threads_decision: Some(read.clone()),
        familiar: Some(FamiliarRestriction::Unrestricted),
    };
    admit(
        catalog,
        &AssignmentProposal {
            catalog_digest: catalog.catalog_digest().clone(),
            assignments: vec![
                assignment("implementer", implementer),
                assignment("reviewer", reviewer),
            ],
        },
    )
    .unwrap()
}

fn association() -> Association<'static> {
    Association {
        producer: "producer",
        invocation: "invocation",
        attempt: "attempt",
        packet: b"authenticated review packet",
        pin: b"independent producer pin",
    }
}

/// A reserved execution with the clean admitted set bound to it.
fn bound(dir: &Path, catalog: &ResolvedCatalog) -> (String, AdmittedAssignments) {
    let execution = automation::reserve(dir, &association(), b"permit", |_| true)
        .unwrap()
        .execution;
    let set = admitted(catalog, "worker-a", "worker-b");
    role::bind(dir, &execution, &set, catalog).unwrap();
    (execution, set)
}

fn conflict<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::Conflict)), "{result:?}");
}

fn raw(dir: &Path) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(dir.join(DB)).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    db
}

#[test]
fn the_reviewer_lane_needs_the_exact_retained_proposal() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, set) = bound(&dir, &catalog);
    let a = association();
    let admission = Admission {
        admitted: &set,
        catalog: &catalog,
    };
    let reserve = |lane, predecessor: Option<&[u8]>, fresh: bool| {
        lane::reserve(&dir, &execution, &a, lane, admission, predecessor, || fresh)
    };

    // No reviewer before the implementer's result exists.
    conflict(reserve(REVIEWER, Some(b"proposal"), true));
    // The implementer consumes no predecessor.
    conflict(reserve(IMPLEMENTER, Some(b"proposal"), true));
    assert!(matches!(
        reserve(IMPLEMENTER, None, false),
        Err(Error::Expired)
    ));
    let first = reserve(IMPLEMENTER, None, true).unwrap();
    assert_eq!(lane::entries(&dir, "implementer").unwrap(), 0);
    conflict(reserve(IMPLEMENTER, None, true));
    let first = first.observe_entry(b"implementer entry").unwrap();
    assert_eq!(lane::entries(&dir, "implementer").unwrap(), 1);
    // An entered implementer has still retained nothing.
    conflict(reserve(REVIEWER, Some(b"proposal"), true));
    first.retain(b"proposal").unwrap();

    // The reviewer must name the retained proposal, byte for byte.
    conflict(reserve(REVIEWER, None, true));
    conflict(reserve(REVIEWER, Some(b"changed"), true));
    assert!(matches!(
        reserve(REVIEWER, Some(b"proposal"), false),
        Err(Error::Expired)
    ));
    reserve(REVIEWER, Some(b"proposal"), true)
        .unwrap()
        .observe_entry(b"reviewer entry")
        .unwrap()
        .retain(b"approved")
        .unwrap();
    conflict(reserve(REVIEWER, Some(b"proposal"), true));

    // Reopen from independent reads after all writer handles have left scope.
    let first = lane::lookup(&dir, &execution, &a, IMPLEMENTER)
        .unwrap()
        .unwrap();
    let second = lane::lookup(&dir, &execution, &a, REVIEWER)
        .unwrap()
        .unwrap();
    assert_eq!(first.entry.as_deref(), Some(&b"implementer entry"[..]));
    assert_eq!(first.result.as_deref(), Some(&b"proposal"[..]));
    assert_eq!(second.entry.as_deref(), Some(&b"reviewer entry"[..]));
    assert_eq!(second.result.as_deref(), Some(&b"approved"[..]));
    assert_eq!(lane::entries(&dir, "implementer").unwrap(), 1);
    assert_eq!(lane::entries(&dir, "reviewer").unwrap(), 1);
    assert_eq!(lane::entries(&dir, "digest").unwrap(), 0);

    // The committed plan names the original binding's pins.
    let binding = role::lookup(&dir, &execution).unwrap().unwrap();
    let (planned_catalog, planned_set): (String, String) = raw(&dir)
        .query_row("SELECT catalog,admitted FROM plans", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(planned_catalog, catalog.catalog_digest().as_str());
    assert_eq!(planned_set, binding.digest.as_str());

    // The pair host database was never created, and the host admitted nothing new.
    assert!(!dir.join("automation-pair-host.sqlite3").exists());
    assert_eq!(automation::host_count(&dir).unwrap(), 0);
}

#[test]
fn lookup_never_creates_a_store() {
    let (_home, dir) = home();
    assert!(
        lane::lookup(&dir, "exe-1", &association(), IMPLEMENTER)
            .unwrap()
            .is_none()
    );
    assert_eq!(lane::entries(&dir, "implementer").unwrap(), 0);
    assert!(!dir.exists());
}

#[test]
fn a_lane_is_claimed_only_under_the_original_binding() {
    let (_home, dir) = home();
    let catalog = catalog();
    let a = association();
    let execution = automation::reserve(&dir, &a, b"permit", |_| true)
        .unwrap()
        .execution;
    let set = admitted(&catalog, "worker-a", "worker-b");
    let admission = Admission {
        admitted: &set,
        catalog: &catalog,
    };

    // Nothing is bound yet, so no lane exists to claim.
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        IMPLEMENTER,
        admission,
        None,
        || true,
    ));
    assert!(!dir.join(DB).exists());
    role::bind(&dir, &execution, &set, &catalog).unwrap();

    // A different admitted set is not the original, whoever its workers are.
    for (implementer, reviewer) in [("worker-b", "worker-a"), ("worker-a", "worker-c")] {
        let changed = admitted(&catalog, implementer, reviewer);
        conflict(lane::reserve(
            &dir,
            &execution,
            &a,
            IMPLEMENTER,
            Admission {
                admitted: &changed,
                catalog: &catalog,
            },
            None,
            || true,
        ));
    }
    // A widened effective grant is a different set too.
    let mut widened = set.clone();
    widened.assignments[1].effective_grant = widened.assignments[0].effective_grant.clone();
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        IMPLEMENTER,
        Admission {
            admitted: &widened,
            catalog: &catalog,
        },
        None,
        || true,
    ));
    // A role the bound set does not assign has no lane.
    for unknown in ["digest", "verifier", "approver", "Implementer", ""] {
        conflict(lane::reserve(
            &dir,
            &execution,
            &a,
            Lane {
                role: unknown,
                enrollment: b"signed enrollment",
            },
            admission,
            None,
            || true,
        ));
    }
    // An empty or oversized enrollment is outside the ledger.
    for enrollment in [&b""[..], &[b'e'; 16 * 1024 + 1][..]] {
        conflict(lane::reserve(
            &dir,
            &execution,
            &a,
            Lane {
                role: "implementer",
                enrollment,
            },
            admission,
            None,
            || true,
        ));
    }
    // Another execution, or another producer pin, is not the original reservation.
    conflict(lane::reserve(
        &dir,
        "exe-other",
        &a,
        IMPLEMENTER,
        admission,
        None,
        || true,
    ));
    let repinned = Association {
        pin: b"another producer pin",
        ..association()
    };
    conflict(lane::reserve(
        &dir,
        &execution,
        &repinned,
        IMPLEMENTER,
        admission,
        None,
        || true,
    ));

    // Every refusal left the ledger without a claim, and the original still claims.
    assert!(
        lane::lookup(&dir, &execution, &a, IMPLEMENTER)
            .unwrap()
            .is_none()
    );
    lane::reserve(&dir, &execution, &a, IMPLEMENTER, admission, None, || true).unwrap();
}

#[test]
fn an_unresolved_lane_is_never_claimed_again() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, set) = bound(&dir, &catalog);
    let a = association();
    let admission = Admission {
        admitted: &set,
        catalog: &catalog,
    };
    drop(lane::reserve(&dir, &execution, &a, IMPLEMENTER, admission, None, || true).unwrap());

    let pending = lane::lookup(&dir, &execution, &a, IMPLEMENTER)
        .unwrap()
        .unwrap();
    assert_eq!((pending.entry, pending.result), (None, None));
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        IMPLEMENTER,
        admission,
        None,
        || true,
    ));
    // The same role under another signed enrollment is not this lane.
    let changed = Lane {
        role: "implementer",
        enrollment: b"another enrollment",
    };
    conflict(lane::lookup(&dir, &execution, &a, changed));
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        changed,
        admission,
        None,
        || true,
    ));
    // The reviewer stays closed behind the unresolved implementer.
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        REVIEWER,
        admission,
        Some(b"proposal"),
        || true,
    ));
    assert_eq!(lane::entries(&dir, "implementer").unwrap(), 0);
}

#[test]
fn parent_closure_cannot_overtake_a_lane_claim() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, set) = bound(&dir, &catalog);
    let a = association();
    let mut closer = rusqlite::Connection::open(dir.join("automation.sqlite3")).unwrap();
    closer.busy_timeout(std::time::Duration::ZERO).unwrap();

    // Race the same writer transaction as retain_checked, synchronously at the
    // freshness check. No scheduler delay or lock timeout decides the order.
    let claim = lane::reserve(
        &dir,
        &execution,
        &a,
        IMPLEMENTER,
        Admission {
            admitted: &set,
            catalog: &catalog,
        },
        None,
        || {
            let error = closer
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .expect_err("the parent must stay locked until the claim commits");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            true
        },
    )
    .unwrap();

    // Holding the claim through worker I/O must not block subsequent closure.
    automation::retain(&dir, &a, &execution, b"signed receipt").unwrap();
    drop(claim);
    assert_eq!(
        automation::lookup(&dir, &a)
            .unwrap()
            .unwrap()
            .receipt
            .as_deref(),
        Some(b"signed receipt".as_slice())
    );
}

#[test]
fn a_closed_reservation_claims_nothing() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, set) = bound(&dir, &catalog);
    let a = association();
    automation::retain(&dir, &a, &execution, b"signed receipt").unwrap();
    conflict(lane::reserve(
        &dir,
        &execution,
        &a,
        IMPLEMENTER,
        Admission {
            admitted: &set,
            catalog: &catalog,
        },
        None,
        || true,
    ));
}

/// Claims the implementer, retains `proposal`, and returns the raw connection.
fn with_proposal(dir: &Path, catalog: &ResolvedCatalog) -> (String, rusqlite::Connection) {
    let (execution, set) = bound(dir, catalog);
    lane::reserve(
        dir,
        &execution,
        &association(),
        IMPLEMENTER,
        Admission {
            admitted: &set,
            catalog,
        },
        None,
        || true,
    )
    .unwrap()
    .observe_entry(b"implementer entry")
    .unwrap()
    .retain(b"proposal")
    .unwrap();
    (execution, raw(dir))
}

const RAW_CLAIM: &str = "INSERT INTO claims (execution,role,worker,enrollment,producer,invocation,attempt,packet) VALUES (?,?,?,x'01','producer','invocation','attempt',x'02')";

#[test]
fn the_store_refuses_a_self_review_without_the_resolver() {
    let (_home, dir) = home();
    let catalog = catalog();

    // The role host store already refuses the forged set, so it never binds.
    let execution = automation::reserve(&dir, &association(), b"permit", |_| true)
        .unwrap()
        .execution;
    let mut forged = admitted(&catalog, "worker-a", "worker-b");
    for row in &mut forged.assignments {
        row.enrollment = "worker-a".to_owned();
    }
    conflict(role::bind(&dir, &execution, &forged, &catalog));
    drop(dir);

    // The lane ledger refuses it too, for a writer that skipped every check above it.
    let (_home, dir) = home();
    let (execution, db) = with_proposal(&dir, &catalog);
    let error = db
        .execute(
            RAW_CLAIM,
            rusqlite::params![execution, "reviewer", "worker-a"],
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("separated roles share a worker"),
        "{error}"
    );
    // A different worker is not refused by that rule.
    db.execute(
        RAW_CLAIM,
        rusqlite::params![execution, "reviewer", "worker-b"],
    )
    .unwrap();
}

#[test]
fn the_store_refuses_a_reviewer_claim_before_the_proposal_is_retained() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, set) = bound(&dir, &catalog);
    let claim = lane::reserve(
        &dir,
        &execution,
        &association(),
        IMPLEMENTER,
        Admission {
            admitted: &set,
            catalog: &catalog,
        },
        None,
        || true,
    )
    .unwrap();
    let db = raw(&dir);
    let refused = |db: &rusqlite::Connection| {
        let error = db
            .execute(
                RAW_CLAIM,
                rusqlite::params![execution, "reviewer", "worker-b"],
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("a dependency has no retained result"),
            "{error}"
        );
    };
    // Claimed, then entered: the implementer has still retained nothing.
    refused(&db);
    let entered = claim.observe_entry(b"implementer entry").unwrap();
    refused(&db);
    // A result needs its entry, and an entry needs its claim.
    assert!(
        db.execute(
            "INSERT INTO results VALUES (?,'reviewer',x'03')",
            [&execution]
        )
        .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO entries VALUES (?,'reviewer',x'03')",
            [&execution]
        )
        .is_err()
    );
    entered.retain(b"proposal").unwrap();
    db.execute(
        RAW_CLAIM,
        rusqlite::params![execution, "reviewer", "worker-b"],
    )
    .unwrap();
    // Retained bytes are written once.
    assert!(
        db.execute(
            "INSERT INTO results VALUES (?,'implementer',x'04')",
            [&execution]
        )
        .is_err()
    );
}

#[test]
fn the_role_key_check_refuses_what_the_catalog_would() {
    let (_home, dir) = home();
    let catalog = catalog();
    let (execution, db) = with_proposal(&dir, &catalog);
    for key in [
        "",
        "Reviewer",
        "1reviewer",
        "re__viewer",
        "reviewer_",
        "re-viewer",
        &"r".repeat(65),
    ] {
        assert!(
            db.execute(RAW_CLAIM, rusqlite::params![execution, key, "worker-c"])
                .is_err(),
            "{key:?}"
        );
    }
    // The CHECK holds the key format, not a list of roles.
    db.execute(
        RAW_CLAIM,
        rusqlite::params![execution, "approver", "worker-c"],
    )
    .unwrap();
}

#[test]
fn a_changed_schema_is_refused() {
    for dropped in ["claims_separated", "claims_dependent"] {
        let (_home, dir) = home();
        let catalog = catalog();
        let (execution, db) = with_proposal(&dir, &catalog);
        // Without either trigger, the store could no longer enforce its rules.
        db.execute(&format!("DROP TRIGGER {dropped}"), []).unwrap();
        drop(db);
        assert!(matches!(
            lane::lookup(&dir, &execution, &association(), IMPLEMENTER),
            Err(Error::Storage)
        ));
        assert!(matches!(
            lane::entries(&dir, "implementer"),
            Err(Error::Storage)
        ));
    }
}

#[derive(Clone, Debug)]
enum Step {
    Claim(&'static str, &'static str),
    Enter(&'static str),
    Retain(&'static str),
}

fn step() -> impl Strategy<Value = Step> {
    let role = prop_oneof![Just("implementer"), Just("reviewer")];
    let worker = prop_oneof![Just("worker-a"), Just("worker-b"), Just("worker-c")];
    prop_oneof![
        (role.clone(), worker).prop_map(|(role, worker)| Step::Claim(role, worker)),
        role.clone().prop_map(Step::Enter),
        role.prop_map(Step::Retain),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever a writer attempts, in any order, the ledger never holds one worker in both
    /// separated roles, a reviewer claim without a retained proposal, or evidence out of order.
    #[test]
    fn no_write_order_breaks_separation_or_dependency(steps in prop::collection::vec(step(), 1..24)) {
        let (_home, dir) = home();
        let catalog = catalog();
        // The plan, separations and dependencies of a second execution, written as `reserve`
        // writes them, with every later write made directly against the database.
        let (seeded, db) = with_proposal(&dir, &catalog);
        db.execute_batch(&format!(
            "INSERT INTO plans SELECT 'exe-raw',catalog,admitted FROM plans WHERE execution='{seeded}';
             INSERT INTO separations SELECT 'exe-raw',role,other FROM separations WHERE execution='{seeded}';
             INSERT INTO dependencies SELECT 'exe-raw',role,needs FROM dependencies WHERE execution='{seeded}';"
        )).unwrap();
        let mut retained_before_reviewer = true;
        for (index, step) in steps.iter().enumerate() {
            let proposal: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM results WHERE execution='exe-raw' AND role='implementer')",
                [], |row| row.get(0)).unwrap();
            let written = match step {
                Step::Claim(role, worker) => db.execute(
                    "INSERT INTO claims (execution,role,worker,enrollment,producer,invocation,attempt,packet)
                     VALUES ('exe-raw',?,?,x'01','p',?,?,x'02')",
                    rusqlite::params![role, worker, format!("i{index}"), format!("a{index}")],
                ),
                Step::Enter(role) => db.execute("INSERT INTO entries VALUES ('exe-raw',?,x'03')", [role]),
                Step::Retain(role) => db.execute("INSERT INTO results VALUES ('exe-raw',?,x'04')", [role]),
            };
            if matches!(step, Step::Claim("reviewer", _)) && written.is_ok() {
                retained_before_reviewer &= proposal;
            }
        }
        prop_assert!(retained_before_reviewer);
        let shared: i64 = db.query_row(
            "SELECT COUNT(*) FROM claims AS a JOIN claims AS b USING(execution,worker)
             WHERE a.execution='exe-raw' AND a.role='implementer' AND b.role='reviewer'",
            [], |row| row.get(0)).unwrap();
        prop_assert_eq!(shared, 0);
        let unordered: i64 = db.query_row(
            "SELECT (SELECT COUNT(*) FROM entries LEFT JOIN claims USING(execution,role) WHERE claims.role IS NULL)
                  + (SELECT COUNT(*) FROM results LEFT JOIN entries USING(execution,role) WHERE entries.role IS NULL)",
            [], |row| row.get(0)).unwrap();
        prop_assert_eq!(unordered, 0);
        let duplicated: i64 = db.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM claims WHERE execution='exe-raw' GROUP BY role HAVING COUNT(*) > 1)",
            [], |row| row.get(0)).unwrap();
        prop_assert_eq!(duplicated, 0);
    }

    /// Through the store's own interface, the lanes run exactly when the two workers differ.
    #[test]
    fn the_lanes_run_exactly_when_the_workers_differ(
        implementer in prop_oneof![Just("worker-a"), Just("worker-b")],
        reviewer in prop_oneof![Just("worker-a"), Just("worker-b")],
    ) {
        let (_home, dir) = home();
        let catalog = catalog();
        let a = association();
        let execution = automation::reserve(&dir, &a, b"permit", |_| true).unwrap().execution;
        let mut set = admitted(&catalog, "worker-a", "worker-b");
        set.assignments[0].enrollment = implementer.to_owned();
        set.assignments[1].enrollment = reviewer.to_owned();
        let admission = Admission { admitted: &set, catalog: &catalog };
        let bound = role::bind(&dir, &execution, &set, &catalog);
        let claimed = lane::reserve(&dir, &execution, &a, IMPLEMENTER, admission, None, || true);
        if implementer == reviewer {
            prop_assert!(matches!(bound, Err(Error::Conflict)));
            prop_assert!(matches!(claimed, Err(Error::Conflict)));
        } else {
            prop_assert!(bound.is_ok());
            claimed.unwrap().observe_entry(b"entry").unwrap().retain(b"proposal").unwrap();
            lane::reserve(&dir, &execution, &a, REVIEWER, admission, Some(b"proposal"), || true).unwrap();
        }
    }
}

#[test]
fn recovery_rechecks_the_claimed_workers_and_the_whole_bound_plan() {
    for change in [
        "UPDATE claims SET worker='foreign' WHERE role='implementer'",
        "UPDATE claims SET worker='worker-a' WHERE role='reviewer'",
        "UPDATE plans SET catalog='other'",
        "UPDATE plans SET admitted='other'",
        "DELETE FROM dependencies",
        "DELETE FROM separations",
        "INSERT INTO dependencies SELECT execution,'extra',role FROM claims",
        "INSERT INTO claims SELECT execution,'extra',worker,enrollment,producer,invocation,attempt,packet FROM claims WHERE role='reviewer'",
    ] {
        let (_home, dir) = home();
        let catalog = catalog();
        let (execution, set) = bound(&dir, &catalog);
        let admission = Admission {
            admitted: &set,
            catalog: &catalog,
        };
        let inspect = || lane::verify_claims(&dir, &execution, admission);
        inspect().unwrap();
        assert!(!dir.join(DB).exists());
        let implementer = lane::reserve(
            &dir,
            &execution,
            &association(),
            IMPLEMENTER,
            admission,
            None,
            || true,
        )
        .unwrap();
        inspect().unwrap();
        implementer
            .observe_entry(b"entered")
            .unwrap()
            .retain(b"proposal")
            .unwrap();
        let reviewer = lane::reserve(
            &dir,
            &execution,
            &association(),
            REVIEWER,
            admission,
            Some(b"proposal"),
            || true,
        )
        .unwrap();
        inspect().unwrap();
        drop(reviewer);
        raw(&dir).execute_batch(change).unwrap();
        conflict(inspect());
        assert_eq!(lane::entries(&dir, "implementer").unwrap(), 1);
        assert_eq!(lane::entries(&dir, "reviewer").unwrap(), 0);
    }
}

#[test]
fn mission_inspection_rechecks_role_binding_projections_even_before_lane_entry() {
    for change in [
        "UPDATE claims SET enrollment='different' WHERE role='reviewer'",
        "DELETE FROM claims WHERE role='implementer'",
        "DELETE FROM separations",
        "INSERT INTO claims SELECT execution,'extra',enrollment FROM claims WHERE role='reviewer'",
        "UPDATE assignments SET catalog=digest",
    ] {
        let (_home, dir) = home();
        let catalog = catalog();
        let (execution, set) = bound(&dir, &catalog);
        let admission = Admission {
            admitted: &set,
            catalog: &catalog,
        };
        let db = rusqlite::Connection::open(dir.join("automation-role-host.sqlite3")).unwrap();
        db.execute_batch(change).unwrap();
        conflict(lane::verify_claims(&dir, &execution, admission));
        assert!(!dir.join(DB).exists());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn only_the_original_worker_can_be_reported_across_reopen(
        worker in prop_oneof![Just("worker-a".to_owned()), Just("worker-b".to_owned()), "[a-z-]{1,24}"],
        change_role_store in any::<bool>(),
    ) {
        let (_home, dir) = home();
        let catalog = catalog();
        let (execution, set) = bound(&dir, &catalog);
        let admission = Admission { admitted: &set, catalog: &catalog };
        drop(lane::reserve(&dir,&execution,&association(),IMPLEMENTER,admission,None,|| true).unwrap());
        let (file,sql) = if change_role_store {
            ("automation-role-host.sqlite3","UPDATE claims SET enrollment=? WHERE role='implementer'")
        } else {
            (DB,"UPDATE claims SET worker=? WHERE role='implementer'")
        };
        let db=rusqlite::Connection::open(dir.join(file)).unwrap();
        prop_assert_eq!(db.execute(sql,[&worker]).unwrap(),1);
        drop(db);
        let observed=lane::verify_claims(&dir,&execution,admission);
        prop_assert_eq!(observed.is_ok(),worker=="worker-a");
        prop_assert_eq!(lane::entries(&dir,"implementer").unwrap(),0);
    }
}
