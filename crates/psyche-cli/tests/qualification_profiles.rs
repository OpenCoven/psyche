//! Regression coverage for shipped qualification-profile runners.
#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn role_catalog_stop_cases_keep_their_deterministic_gates() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = Command::new("python3")
        .args(["-B", "profiles/authenticated-automation/test_role_stop.py"])
        .current_dir(root)
        .status()
        .expect("python3 must run the role-catalog qualification regression");

    assert!(
        status.success(),
        "role-catalog qualification regression failed"
    );
}
