#![allow(clippy::unwrap_used, reason = "test process and JSON assertions")]
//! Invoke the actual transformation binary. These tests do not establish containment.
use psyche_core::digest::Sha256Digest;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn request(case: &str, input: &str, strategy: &str) -> Value {
    json!({"profile":"psyche.rehearsal.read-only.v1","attempt":Sha256Digest::from_raw_bytes(strategy.as_bytes()),
        "scenario":case,"strategy":strategy,"input":input,"inputDigest":Sha256Digest::from_raw_bytes(input.as_bytes())})
}

fn invoke(frame: &str) -> Output {
    let mut worker = Command::new(env!("CARGO_BIN_EXE_psyche-rehearsal-worker"))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(worker.stdin.take().unwrap(), "{frame}").unwrap();
    worker.wait_with_output().unwrap()
}

#[test]
fn candidates_preserve_the_same_criteria_and_exact_bytes() {
    for (case, input, expected) in [
        (
            "startup",
            r#"{"version":1,"name":"field-notes","account":{"required":true}}"#,
            r#"{"mode":"local","name":"field-notes","version":2}"#,
        ),
        (
            "schema",
            "id,usd\n01,14.85\n02,0.07\n03,10.00\n",
            "id,cents\n01,1485\n02,7\n03,1000\n",
        ),
        (
            "compatibility",
            r#"{"component":"mac-desktop","status":"pending","proof":{"revision":8,"observed":"simulator"}}"#,
            r#"{"component":"mac-desktop","publishable":false,"source":8,"status":"unverified"}"#,
        ),
    ] {
        for strategy in ["direct", "staged"] {
            let body = request(case, input, strategy);
            let result = invoke(&body.to_string());
            assert!(result.status.success(), "{case} {strategy}");
            let out: Value = serde_json::from_slice(&result.stdout).unwrap();
            for field in ["attempt", "strategy", "scenario", "profile", "inputDigest"] {
                assert_eq!(out[field], body[field]);
            }
            assert_eq!(out["artifact"], expected);
            assert_eq!(
                out["artifactDigest"],
                json!(Sha256Digest::from_raw_bytes(expected.as_bytes()))
            );
        }
    }
}

#[test]
fn malformed_or_expanded_requests_produce_no_candidate() {
    let valid = request("schema", "id,usd\n01,1.10\n", "direct");
    let mut cases = vec![];
    for (key, value) in [
        ("profile", "unknown"),
        ("strategy", "apply"),
        ("path", "private-content"),
        ("input", "id,usd\n01,1.00\n"),
    ] {
        let mut body = valid.clone();
        body[key] = json!(value);
        cases.push(body.to_string());
    }
    cases.push(
        valid
            .to_string()
            .replacen('{', r#"{"input":"private-content","#, 1),
    );
    for input in [
        "id,usd\n01,0.001\n",
        "id,usd\n01,1.00\n01,2.00\n",
        "id,usd\n01,184467440737095517.00\n",
        "id,usd\n",
        "id,usd\n01,-1.00\n",
    ] {
        cases.push(request("schema", input, "staged").to_string());
    }
    cases.push(request("startup", &"z".repeat(4097), "direct").to_string());
    cases.push(
        request(
            "startup",
            r#"{"version":1,"name":"a","name":"b","account":{"required":true}}"#,
            "direct",
        )
        .to_string(),
    );
    cases.push(
        request(
            "compatibility",
            r#"{"component":"app","status":"pending","proof":{"revision":8,"observed":"claimed"}}"#,
            "staged",
        )
        .to_string(),
    );
    for frame in cases {
        let result = invoke(&frame);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("private-content"));
    }
}
