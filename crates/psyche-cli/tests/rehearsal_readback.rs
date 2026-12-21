//! Malformed and missing evidence must be indistinguishable on every platform.
use serde_json::{Value, json};
use std::fs;

#[test]
fn malformed_pins_and_missing_stores_are_quiet_and_leave_no_state() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("psyche.toml");
    let data = temp.path().join("missing");
    let check = |input: Vec<u8>| {
        let out = assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
            .env("TOKIO_WORKER_THREADS", "1")
            .arg("--config")
            .arg(&config)
            .arg("rehearsal-inspect")
            .write_stdin(input)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(i32::from(psyche_cli::EXIT_UNAVAILABLE))
        );
        assert!(out.stderr.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!({"status":"unavailable"})
        );
        assert!(!data.exists());
    };
    check(Vec::new());
    fs::write(&config,format!("schema_version = 'psyche.config.v1'\ndata_dir = '{}'\n[coven]\nsocket = 'local.sock'\nrequired_api_version = 'coven.daemon.v1'\n",data.display())).unwrap();
    let hash = |i| format!("sha256:{i:064x}");
    let pin = |i| json!({"execution":format!("psyche-execution:{i:026}"),"fingerprint":hash(i)});
    let request = json!({
        "profile":"psyche.rehearsal-readback.v1",
        "chain":[{"intent":"int_00000000000000000000000174","fingerprint":hash(0)}],
        "attempts":[pin(1),pin(2)]
    });
    let input = request.to_string();
    check(input.as_bytes().to_vec());
    check(input.as_bytes()[..input.len() - 1].to_vec());
    check(input.replacen('{', r#"{"attempts":[],"#, 1).into_bytes());
    check(b"{}".to_vec());
    check(vec![b' '; 16 * 1024 + 1]);
    check(vec![b'['; 8192]);
}
