//! Process-abort helper for package-local SQLite atomicity tests.

use std::path::Path;

use psyche_store::migration_test_support::{
    MigrationFaultPoint, StoreFaultPoint, run_admission_with_fault, run_migration_with_fault,
    run_store_with_fault, run_transition_with_fault,
};

const EXIT_BEFORE_COMMIT: &str = "exit-before-commit";
const EXIT_AFTER_RECORD_BEFORE_TRANSITION: &str = "exit-after-record-before-transition";
const EXIT_AFTER_BINDING_REVISION_BEFORE_COMMIT: &str = "exit-after-binding-revision-before-commit";
const EXIT_AFTER_COMMIT_BEFORE_CHECKPOINT: &str = "exit-after-commit-before-checkpoint";
const EXIT_DURING_MIGRATION: &str = "exit-during-migration";
const EXIT_AFTER_ADMISSION_BEFORE_COMMIT: &str = "exit-after-admission-before-commit";
const EXIT_AFTER_TRANSITION_BEFORE_COMMIT: &str = "exit-after-transition-before-commit";

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let Some(mode) = arguments.next() else {
        fail("expected crash mode and database path");
    };
    let Some(database) = arguments.next() else {
        fail("expected crash mode and database path");
    };
    let extra = arguments.next();
    if arguments.next().is_some() {
        fail("expected crash mode and database path");
    }
    let Some(mode) = mode.to_str() else {
        fail("unknown crash mode");
    };
    // Only the admission and transition modes take a third argument: the
    // document or transition file.
    let takes_file =
        mode == EXIT_AFTER_ADMISSION_BEFORE_COMMIT || mode == EXIT_AFTER_TRANSITION_BEFORE_COMMIT;
    if takes_file != extra.is_some() {
        fail("expected crash mode and database path");
    }

    let database = Path::new(&database);
    let result = match mode {
        EXIT_BEFORE_COMMIT => run_store_with_fault(database, StoreFaultPoint::BeforeCommit),
        EXIT_AFTER_RECORD_BEFORE_TRANSITION => {
            run_store_with_fault(database, StoreFaultPoint::AfterRecordBeforeTransition)
        }
        EXIT_AFTER_BINDING_REVISION_BEFORE_COMMIT => {
            run_store_with_fault(database, StoreFaultPoint::AfterBindingRevisionBeforeCommit)
        }
        EXIT_AFTER_COMMIT_BEFORE_CHECKPOINT => {
            run_store_with_fault(database, StoreFaultPoint::AfterCommitBeforeCheckpoint)
        }
        EXIT_DURING_MIGRATION => run_migration_with_fault(
            database,
            MigrationFaultPoint::AfterMigrationSqlBeforeUserVersion,
        ),
        EXIT_AFTER_ADMISSION_BEFORE_COMMIT => {
            let Some(document) = extra else {
                fail("expected a document file");
            };
            let Ok(bytes) = std::fs::read(document) else {
                fail("unreadable document file");
            };
            run_admission_with_fault(database, &bytes)
        }
        EXIT_AFTER_TRANSITION_BEFORE_COMMIT => {
            let Some(transition) = extra else {
                fail("expected a transition file");
            };
            let Ok(bytes) = std::fs::read(transition) else {
                fail("unreadable transition file");
            };
            run_transition_with_fault(database, &bytes)
        }
        _ => fail("unknown crash mode"),
    };
    if let Err(error) = result {
        fail(&error.to_string());
    }
}

fn fail(message: &str) -> ! {
    eprintln!("crash_writer: {message}");
    std::process::exit(2);
}
