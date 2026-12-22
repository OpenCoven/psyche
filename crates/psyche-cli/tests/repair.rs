//! The opt-in repair profile never accepts an unpinned observation.
#![allow(clippy::unwrap_used)]
use std::fs;

#[test]
fn no_profile_no_authority() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("psyche.toml");
    fs::write(&config,format!("schema_version = 'psyche.config.v1'\ndata_dir = '{}'\n[coven]\nsocket = 'local.sock'\nrequired_api_version = 'coven.daemon.v1'\n", dir.path().join("data").display())).unwrap();
    for op in ["repair-inspect", "repair-record"] {
        let out = assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
            .arg("--config")
            .arg(&config)
            .arg(op)
            .write_stdin("{}")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            r#"{"status":"profile_disabled"}"#
        );
        assert!(!dir.path().join("data").exists());
    }
}

#[test]
fn independent_oracles_and_signed_recovery() {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles/repair/qualify.mjs");
    let run = std::process::Command::new("node")
        .arg(script)
        .arg(assert_cmd::cargo::cargo_bin!("psyche"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let output = String::from_utf8(run.stdout).unwrap();
    assert!(output.contains("\"checks\""));
}
