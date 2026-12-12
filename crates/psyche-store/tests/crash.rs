#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::path::Path;
use std::process::{Command, Output};

use psyche_core::contracts::{CanonicalDocument, ContractError, RecordKind, SchemaKind};
use psyche_core::digest::digest;
use psyche_core::id::RecordId;
use psyche_store::{CURRENT_DATABASE_VERSION, Store, StoreError};
use rusqlite::{Connection, OptionalExtension};

const BASELINE_INTENT_ID: &str = "int_01J00000000000000000000001";
const COMMITTED_INTENT_ID: &str = "int_01J00000000000000000000002";
const PENDING_INTENT_ID: &str = "int_01J00000000000000000000003";
const ATTEMPT_ID: &str = "att_01J00000000000000000000004";

#[test]
fn binding_transaction_primitive_rejects_invalid_contract_before_writing() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");

    let error =
        psyche_store::migration_test_support::insert_invalid_binding_with_production_primitive(
            &database,
        )
        .unwrap_err();

    assert!(matches!(
        error,
        StoreError::Contract(ContractError::InvalidShape {
            schema: SchemaKind::ExecutionBinding,
            field: "request_valid_until",
        })
    ));
    let connection = Connection::open(&database).unwrap();
    assert_eq!(row_count(&connection, "execution_binding_revisions"), 0);
}

const CRASH_MODES: [&str; 4] = [
    "exit-before-commit",
    "exit-after-record-before-transition",
    "exit-after-binding-revision-before-commit",
    "exit-after-commit-before-checkpoint",
];

#[test]
fn killed_writer_exposes_only_committed_state_after_reopen() {
    for mode in CRASH_MODES {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("private").join("psyche.sqlite3");

        let output = run_crash_writer(mode, &database);
        if mode != "exit-after-commit-before-checkpoint" {
            let expected_witness = match mode {
                "exit-before-commit" => "fault-ready:exit-before-commit:record+transition",
                "exit-after-record-before-transition" => {
                    "fault-ready:exit-after-record-before-transition:record-only"
                }
                "exit-after-binding-revision-before-commit" => {
                    "fault-ready:exit-after-binding-revision-before-commit:binding-revision"
                }
                _ => unreachable!(),
            };
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .any(|line| line == expected_witness),
                "{mode} did not prove the write was attempted"
            );
        }
        assert_integrity(&database);

        let store = Store::open(&database).unwrap();
        assert_eq!(store.schema_version().unwrap(), CURRENT_DATABASE_VERSION);
        assert_authenticated_state(&store, mode);
        drop(store);
        Store::open(&database).unwrap();

        let connection = Connection::open(&database).unwrap();
        let committed = mode == "exit-after-commit-before-checkpoint";
        assert_eq!(
            row_count(&connection, "canonical_records"),
            1 + i64::from(committed)
        );
        assert_eq!(row_count(&connection, "execution_binding_revisions"), 2);
        assert_eq!(
            row_count(&connection, "transitions"),
            2 + i64::from(committed)
        );
        assert_eq!(row_count(&connection, "quarantine_records"), 1);
        assert_eq!(row_count(&connection, "audit_events"), 1);
        assert_no_identity_conflicts(&connection);
    }
}

#[test]
fn killed_inside_migration_transaction_rolls_back_before_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");

    let output = run_crash_writer("exit-during-migration", &database);
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .any(|line| line == "fault-ready:exit-during-migration:sql-applied"),
        "migration helper did not reach the post-SQL pre-version fault boundary"
    );

    let connection = Connection::open(&database).unwrap();
    assert_eq!(user_version(&connection), 0);
    assert!(user_tables(&connection).is_empty());
    assert_eq!(integrity_check(&connection), "ok");
    drop(connection);

    let first = Store::open(&database).unwrap();
    assert_eq!(first.schema_version().unwrap(), CURRENT_DATABASE_VERSION);
    drop(first);
    let second = Store::open(&database).unwrap();
    assert_eq!(second.schema_version().unwrap(), CURRENT_DATABASE_VERSION);
    drop(second);

    let migrated = Connection::open(&database).unwrap();
    let expected_path = directory.path().join("private").join("expected.sqlite3");
    let expected = Connection::open(&expected_path).unwrap();
    expected
        .execute_batch(include_str!("fixtures/v1.sql"))
        .unwrap();
    expected
        .execute_batch(include_str!("../migrations/002_transition_evidence.sql"))
        .unwrap();
    drop(migrated);
    drop(expected);
    assert_eq!(schema_snapshot(&database), schema_snapshot(&expected_path));
    let migrated = Connection::open(&database).unwrap();
    assert_eq!(
        row_count(&migrated, "schema_migrations"),
        i64::from(CURRENT_DATABASE_VERSION)
    );
    assert_eq!(integrity_check(&migrated), "ok");
}

#[test]
fn crash_writer_rejects_every_unknown_fault_point() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");
    let output = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg("unknown-fault")
        .arg(&database)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown crash mode"));
    assert!(!database.exists());
}

#[test]
fn killed_admission_leaves_the_approval_unconsumed_and_admittable_once() {
    let vectors =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../psyche-core/tests/fixtures/vectors");
    let read = |name: &str| std::fs::read(vectors.join(name)).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");
    let consumption_file = directory.path().join("consumption.json");
    std::fs::write(
        &consumption_file,
        read("psyche.approval_consumption.v1.json"),
    )
    .unwrap();
    {
        let mut store = Store::open(&database).unwrap();
        store.ingest(&read("psyche.approval.v1.json")).unwrap();
        store
            .ingest(&read("psyche.approval_response.v1.json"))
            .unwrap();
    }

    // The admission mode requires its consumption file.
    let missing = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg("exit-after-admission-before-commit")
        .arg(&database)
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));

    let output = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg("exit-after-admission-before-commit")
        .arg(&database)
        .arg(&consumption_file)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-admission-before-commit:consumption"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&database);

    let mut store = Store::open(&database).unwrap();
    assert_eq!(
        store
            .count_records(SchemaKind::ApprovalConsumption)
            .unwrap(),
        0
    );
    let CanonicalDocument::ApprovalConsumption(consumption) =
        psyche_core::contracts::decode_document(&read("psyche.approval_consumption.v1.json"))
            .unwrap()
    else {
        panic!("not a consumption");
    };
    assert_eq!(
        store.admit_approval_consumption(&consumption).unwrap(),
        psyche_store::AdmissionOutcome::Admitted
    );
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
}

#[test]
fn killed_lease_admission_leaves_the_node_free_for_one_grant() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../psyche-core/tests/fixtures");
    let lease_bytes = std::fs::read(fixtures.join("lease.json")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");
    let lease_file = directory.path().join("lease.json");
    std::fs::write(&lease_file, &lease_bytes).unwrap();
    drop(Store::open(&database).unwrap());

    let output = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg("exit-after-admission-before-commit")
        .arg(&database)
        .arg(&lease_file)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-admission-before-commit:lease"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&database);

    let mut store = Store::open(&database).unwrap();
    assert_eq!(store.count_records(SchemaKind::Lease).unwrap(), 0);
    let CanonicalDocument::Lease(lease) =
        psyche_core::contracts::decode_document(&lease_bytes).unwrap()
    else {
        panic!("not a lease");
    };
    assert_eq!(
        store.admit_lease(&lease).unwrap(),
        psyche_store::AdmissionOutcome::Admitted
    );
    assert_eq!(store.audit_admission().unwrap(), Vec::new());
}

/// Decodes a vector after replacing each `(from, to)` substring once.
fn vector_document(name: &str, edits: &[(&str, &str)]) -> CanonicalDocument {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../psyche-core/tests/fixtures/vectors")
        .join(name);
    let mut text = std::fs::read_to_string(path).unwrap();
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{name}: {from}");
        text = text.replacen(from, to, 1);
    }
    psyche_core::contracts::decode_document(text.as_bytes()).unwrap()
}

#[test]
fn killed_transition_append_leaves_the_lane_unadopted_and_appendable_once() {
    use psyche_store::Transition;

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("private").join("psyche.sqlite3");
    let lane = RecordId::parse(RecordKind::GraphNode, "nod_01J00000000000000000000001").unwrap();
    let cited = RecordId::parse(RecordKind::Evidence, "evd_01J00000000000000000000001").unwrap();
    let step = |version: u64, from: Option<&str>, to: &str| {
        Transition::new(
            SchemaKind::GraphNode,
            lane.clone(),
            version,
            from.map(str::to_owned),
            to.to_owned(),
            time::OffsetDateTime::parse(
                "2026-08-05T12:00:00Z",
                &time::format_description::well_known::Rfc3339,
            )
            .unwrap()
                + time::Duration::seconds(i64::try_from(version).unwrap()),
        )
        .unwrap()
    };
    let mut store = Store::open(&database).unwrap();
    for document in [
        vector_document(
            "psyche.graph.v1.json",
            &[(
                "grf_01J00000000000000000000001",
                "grf_01J00000000000000000000002",
            )],
        ),
        vector_document(
            "psyche.graph_node.v1.json",
            &[("\"awaiting_verification\"", "\"proposed\"")],
        ),
        // The evidence names node 1 and the attempt of an adopted binding.
        vector_document(
            "psyche.evidence.v1.json",
            &[
                (
                    "nod_01J00000000000000000000002",
                    "nod_01J00000000000000000000001",
                ),
                (
                    "att_01J00000000000000000000003",
                    "att_01J00000000000000000000001",
                ),
            ],
        ),
    ] {
        store.insert(&document).unwrap();
    }
    let CanonicalDocument::ExecutionBinding(mut binding) =
        vector_document("psyche.execution_binding.v1.json", &[])
    else {
        panic!("not a binding");
    };
    binding.revision = 1;
    binding.previous_revision_digest = None;
    let mut initial = binding.clone();
    initial.adoption_state = psyche_core::contracts::execution::AdoptionState::NotSubmitted;
    initial.cancellation_state = psyche_core::contracts::execution::CancellationState::NotRequested;
    initial.termination_request = None;
    initial.termination_reason_code = None;
    initial.cancellation_acknowledgement = None;
    initial.cancellation_unresolved = None;
    initial.terminal_state = None;
    store
        .insert(&CanonicalDocument::ExecutionBinding(initial.clone()))
        .unwrap();
    let states = ["proposed", "admitted", "ready", "reserved", "dispatching"];
    for (index, state) in states.iter().enumerate() {
        let version = u64::try_from(index).unwrap() + 1;
        let from = index.checked_sub(1).map(|previous| states[previous]);
        let mut transition = step(version, from, state);
        if *state == "dispatching" {
            transition = transition.with_evidence(cited.clone()).unwrap();
        }
        store.append_transition(&transition).unwrap();
    }
    binding = initial.clone();
    binding.adoption_state = psyche_core::contracts::execution::AdoptionState::Adopted;
    binding.revision = 2;
    binding.previous_revision_digest = Some(digest(&initial).unwrap());
    binding.revision_created_at = initial.revision_created_at + time::Duration::seconds(1);
    store
        .insert(&CanonicalDocument::ExecutionBinding(binding))
        .unwrap();
    drop(store);

    let adopted = step(6, Some("dispatching"), "adopted")
        .with_evidence(cited)
        .unwrap();
    let transition_file = directory.path().join("transition.json");
    std::fs::write(&transition_file, serde_json::to_vec(&adopted).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg("exit-after-transition-before-commit")
        .arg(&database)
        .arg(&transition_file)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-transition-before-commit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&database);

    let mut store = Store::open(&database).unwrap();
    let history = store.transitions(&lane).unwrap();
    assert_eq!(history.len(), 5);
    assert_eq!(history.last().unwrap().to_state, "dispatching");
    store.append_transition(&adopted).unwrap();
    store.append_transition(&adopted).unwrap();
    assert_eq!(store.transitions(&lane).unwrap().len(), 6);
    assert_eq!(store.audit_transitions().unwrap(), Vec::new());
}

fn run_crash_writer(mode: &str, database: &Path) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg(mode)
        .arg(database)
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "{mode} unexpectedly returned success"
    );
    assert!(database.exists(), "{mode} did not create a database");
    output
}

fn assert_authenticated_state(store: &Store, mode: &str) {
    let baseline_id = RecordId::parse(RecordKind::Intent, BASELINE_INTENT_ID).unwrap();
    let committed_id = RecordId::parse(RecordKind::Intent, COMMITTED_INTENT_ID).unwrap();
    let pending_id = RecordId::parse(RecordKind::Intent, PENDING_INTENT_ID).unwrap();
    let baseline = store.load(SchemaKind::Intent, &baseline_id).unwrap();
    assert!(matches!(baseline, Some(CanonicalDocument::Intent(_))));
    assert_eq!(
        store.load(SchemaKind::Intent, &pending_id).unwrap(),
        None,
        "uncommitted valid record became visible after {mode}"
    );
    assert!(
        store.transitions(&pending_id).unwrap().is_empty(),
        "uncommitted valid transition became visible after {mode}"
    );
    assert_eq!(
        store
            .load(SchemaKind::Intent, &committed_id)
            .unwrap()
            .is_some(),
        mode == "exit-after-commit-before-checkpoint"
    );

    let attempt_id = RecordId::parse(RecordKind::Attempt, ATTEMPT_ID).unwrap();
    let revisions = store.execution_binding_revisions(&attempt_id).unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[0].revision, 1);
    assert_eq!(revisions[0].previous_revision_digest, None);
    assert_eq!(revisions[1].revision, 2);
    assert_eq!(
        revisions[1].previous_revision_digest.as_ref(),
        Some(&digest(&revisions[0]).unwrap())
    );
    for revision in &revisions {
        revision.validate().unwrap();
    }

    let transitions = store.transitions(&baseline_id).unwrap();
    assert_eq!(transitions.len(), 2);
    assert_eq!(transitions[0].record_version, 1);
    assert_eq!(transitions[0].from_state, None);
    assert_eq!(transitions[1].record_version, 2);
    assert_eq!(
        transitions[1].from_state.as_deref(),
        Some(transitions[0].to_state.as_str())
    );
    for transition in &transitions {
        transition.validate().unwrap();
    }
    let committed_transitions = store.transitions(&committed_id).unwrap();
    if mode == "exit-after-commit-before-checkpoint" {
        assert_eq!(committed_transitions.len(), 1);
        assert_eq!(committed_transitions[0].record_version, 1);
        assert_eq!(committed_transitions[0].from_state, None);
        committed_transitions[0].validate().unwrap();
    } else {
        assert!(committed_transitions.is_empty());
    }

    let audit = store.audit_events().unwrap();
    assert_eq!(audit.len(), 1);
    let quarantine_id = psyche_store::QuarantineId::parse(&audit[0].correlation_id).unwrap();
    let quarantine = store.quarantine_record(&quarantine_id).unwrap().unwrap();
    assert!(quarantine.resolved_at.is_some());
    assert!(quarantine.resolution_code.is_some());
    assert!(quarantine.resolution_digest.is_some());
}

fn assert_integrity(path: &Path) {
    let connection = Connection::open(path).unwrap();
    assert_eq!(integrity_check(&connection), "ok");
}

fn integrity_check(connection: &Connection) -> String {
    connection
        .pragma_query_value(None, "integrity_check", |row| row.get(0))
        .unwrap()
}

fn user_version(connection: &Connection) -> u32 {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn row_count(connection: &Connection, table: &str) -> i64 {
    connection
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

fn user_tables(connection: &Connection) -> Vec<String> {
    let mut statement = connection
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

#[derive(Debug, PartialEq, Eq)]
struct SchemaSnapshot {
    objects: Vec<(String, String, String, String)>,
    tables: Vec<TableSnapshot>,
    indexes: Vec<(String, Vec<String>)>,
}

#[derive(Debug, PartialEq, Eq)]
struct TableSnapshot {
    name: String,
    columns: Vec<String>,
    foreign_keys: Vec<String>,
    indexes: Vec<String>,
}

fn schema_snapshot(path: &Path) -> SchemaSnapshot {
    let connection = Connection::open(path).unwrap();
    let mut objects_statement = connection
        .prepare(
            "
            SELECT type, name, tbl_name, COALESCE(sql, '')
            FROM sqlite_schema
            WHERE name NOT LIKE 'sqlite_%'
            ORDER BY type, name
            ",
        )
        .unwrap();
    let objects = objects_statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();

    let table_names = objects
        .iter()
        .filter(|(kind, _, _, _)| kind == "table")
        .map(|(_, name, _, _)| name.clone())
        .collect::<Vec<_>>();
    let mut index_names = objects
        .iter()
        .filter(|(kind, _, _, _)| kind == "index")
        .map(|(_, name, _, _)| name.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let tables = table_names
        .into_iter()
        .map(|table| {
            let columns = pragma_rows(&connection, &format!("PRAGMA table_info('{table}')"));
            let foreign_keys =
                pragma_rows(&connection, &format!("PRAGMA foreign_key_list('{table}')"));
            let index_list = pragma_rows(&connection, &format!("PRAGMA index_list('{table}')"));
            let mut statement = connection
                .prepare("SELECT name FROM pragma_index_list(?1) ORDER BY name")
                .unwrap();
            let names = statement
                .query_map([&table], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            index_names.extend(names);
            TableSnapshot {
                name: table,
                columns,
                foreign_keys,
                indexes: index_list,
            }
        })
        .collect();

    let indexes = index_names
        .into_iter()
        .map(|index| {
            let columns = pragma_rows(&connection, &format!("PRAGMA index_xinfo('{index}')"));
            (index, columns)
        })
        .collect();

    SchemaSnapshot {
        objects,
        tables,
        indexes,
    }
}

fn pragma_rows(connection: &Connection, pragma: &str) -> Vec<String> {
    use rusqlite::types::ValueRef;

    let mut statement = connection.prepare(pragma).unwrap();
    let column_count = statement.column_count();
    statement
        .query_map([], |row| {
            let mut values = Vec::with_capacity(column_count);
            for index in 0..column_count {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => "null".to_owned(),
                    ValueRef::Integer(value) => value.to_string(),
                    ValueRef::Real(value) => value.to_string(),
                    ValueRef::Text(value) => String::from_utf8_lossy(value).into_owned(),
                    ValueRef::Blob(value) => format!("blob:{}", value.len()),
                };
                values.push(value);
            }
            Ok(values.join("\u{1f}"))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

fn assert_no_identity_conflicts(connection: &Connection) {
    let record_conflict: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM canonical_records GROUP BY kind, record_id HAVING COUNT(*) > 1 LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    let binding_conflict: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM execution_binding_revisions GROUP BY attempt_id, revision HAVING COUNT(*) > 1 LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(record_conflict, None);
    assert_eq!(binding_conflict, None);
}

fn run_role_binding_writer(mode: &str, dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg(mode)
        .arg(dir)
        .output()
        .unwrap()
}

#[test]
fn killed_role_binding_before_commit_leaves_nothing_and_binds_once() {
    use psyche_store::automation::role;
    use psyche_store::migration_test_support::{ROLE_BINDING_EXECUTION, role_binding_fixture};

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let output = run_role_binding_writer("exit-after-role-binding-before-commit", &dir);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-role-binding-before-commit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&dir.join("automation-role-host.sqlite3"));

    // Restart: nothing committed, so nothing is bound.
    assert_eq!(role::lookup(&dir, ROLE_BINDING_EXECUTION).unwrap(), None);
    let (catalog, admitted) = role_binding_fixture(false);
    let bound = role::bind(&dir, ROLE_BINDING_EXECUTION, &admitted, &catalog).unwrap();
    assert!(bound.first);
    let again = role::bind(&dir, ROLE_BINDING_EXECUTION, &admitted, &catalog).unwrap();
    assert!(!again.first);
    assert_eq!(again.binding, bound.binding);
}

#[test]
fn killed_after_role_binding_commit_rebinds_the_original_after_restart() {
    use psyche_store::automation::{Error, role};
    use psyche_store::migration_test_support::{ROLE_BINDING_EXECUTION, role_binding_fixture};

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let output = run_role_binding_writer("exit-after-role-binding-commit", &dir);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-role-binding-commit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&dir.join("automation-role-host.sqlite3"));

    // Restart: the committed original survives and recovery rebinds it.
    let (catalog, admitted) = role_binding_fixture(false);
    let original = role::lookup(&dir, ROLE_BINDING_EXECUTION)
        .unwrap()
        .expect("committed binding survives the abort");
    assert_eq!(original.admitted, admitted.canonical_bytes().unwrap());
    let rebound = role::bind(&dir, ROLE_BINDING_EXECUTION, &admitted, &catalog).unwrap();
    assert!(!rebound.first);
    assert_eq!(rebound.binding, original);

    // A changed role assignment is never written over the original.
    let (_, changed) = role_binding_fixture(true);
    assert!(matches!(
        role::bind(&dir, ROLE_BINDING_EXECUTION, &changed, &catalog),
        Err(Error::Conflict)
    ));
    assert_eq!(
        role::lookup(&dir, ROLE_BINDING_EXECUTION).unwrap(),
        Some(original)
    );
}

fn run_lane_claim_writer(mode: &str, dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_crash_writer"))
        .arg(mode)
        .arg(dir)
        .output()
        .unwrap()
}

#[test]
fn killed_lane_claim_before_commit_leaves_nothing_and_claims_once() {
    use psyche_store::automation::{self, Error, lane, role};
    use psyche_store::migration_test_support::{
        LANE_CLAIM_ENROLLMENT, lane_claim_association, role_binding_fixture,
    };

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let output = run_lane_claim_writer("exit-after-lane-claim-before-commit", &dir);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-lane-claim-before-commit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&dir.join("automation-lane-host.sqlite3"));

    // Restart: the reservation and the binding committed earlier, the claim did not.
    let association = lane_claim_association();
    let execution = automation::lookup(&dir, &association)
        .unwrap()
        .expect("the reservation survives the abort")
        .execution;
    let (catalog, admitted) = role_binding_fixture(false);
    let original = role::lookup(&dir, &execution)
        .unwrap()
        .expect("the binding survives the abort");
    assert_eq!(original.admitted, admitted.canonical_bytes().unwrap());
    let producer = lane::Lane {
        role: "producer",
        enrollment: LANE_CLAIM_ENROLLMENT,
    };
    let admission = lane::Admission {
        admitted: &admitted,
        catalog: &catalog,
    };
    assert!(
        lane::lookup(&dir, &execution, &association, producer)
            .unwrap()
            .is_none()
    );
    assert_eq!(lane::entries(&dir, "producer").unwrap(), 0);

    // No worker was started, so the one opportunity is still available, exactly once.
    let claim = lane::reserve(
        &dir,
        &execution,
        &association,
        producer,
        admission,
        None,
        || true,
    )
    .unwrap();
    assert!(matches!(
        lane::reserve(
            &dir,
            &execution,
            &association,
            producer,
            admission,
            None,
            || true
        ),
        Err(Error::Conflict)
    ));
    claim
        .observe_entry(b"producer entry")
        .unwrap()
        .retain(b"producer result")
        .unwrap();
    assert_eq!(lane::entries(&dir, "producer").unwrap(), 1);
}

#[test]
fn killed_after_lane_claim_commit_stays_unresolved_on_the_original_binding() {
    use psyche_store::automation::{self, Error, lane, role};
    use psyche_store::migration_test_support::{
        LANE_CLAIM_ENROLLMENT, lane_claim_association, role_binding_fixture,
    };

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let output = run_lane_claim_writer("exit-after-lane-claim-commit", &dir);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fault-ready:exit-after-lane-claim-commit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_integrity(&dir.join("automation-lane-host.sqlite3"));

    // Restart: the claim committed, so a worker may have started. Its entry is unknown.
    let association = lane_claim_association();
    let execution = automation::lookup(&dir, &association)
        .unwrap()
        .expect("the reservation survives the abort")
        .execution;
    let (catalog, admitted) = role_binding_fixture(false);
    let producer = lane::Lane {
        role: "producer",
        enrollment: LANE_CLAIM_ENROLLMENT,
    };
    let admission = lane::Admission {
        admitted: &admitted,
        catalog: &catalog,
    };
    let pending = lane::lookup(&dir, &execution, &association, producer)
        .unwrap()
        .expect("the committed claim survives the abort");
    assert_eq!((pending.entry, pending.result), (None, None));

    // The unresolved lane is never claimed again, by the original set or any other.
    assert!(matches!(
        lane::reserve(
            &dir,
            &execution,
            &association,
            producer,
            admission,
            None,
            || true
        ),
        Err(Error::Conflict)
    ));
    let (_, changed) = role_binding_fixture(true);
    assert!(matches!(
        lane::reserve(
            &dir,
            &execution,
            &association,
            producer,
            lane::Admission {
                admitted: &changed,
                catalog: &catalog,
            },
            None,
            || true
        ),
        Err(Error::Conflict)
    ));
    // The dependent lane stays closed: its predecessor has no retained result.
    assert!(matches!(
        lane::reserve(
            &dir,
            &execution,
            &association,
            lane::Lane {
                role: "checker",
                enrollment: b"pinned checker worker",
            },
            admission,
            Some(b"producer result"),
            || true
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(lane::entries(&dir, "producer").unwrap(), 0);

    // Recovery rebinds the original admitted set, unchanged.
    let rebound = role::bind(&dir, &execution, &admitted, &catalog).unwrap();
    assert!(!rebound.first);
    assert_eq!(
        rebound.binding.admitted,
        admitted.canonical_bytes().unwrap()
    );
}
