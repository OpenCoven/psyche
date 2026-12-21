//! Exercise historical recovery across actual CLI process boundaries.
#![allow(
    clippy::unwrap_used,
    reason = "isolated fixtures and subprocess assertions"
)]
use psyche_core::{
    contracts::{CanonicalDocument, IdentitySnapshot, Intent},
    digest::Sha256Digest,
    id::RecordId,
};
use psyche_runtime::finite::{CONSTRAINT, Response, Terms, fingerprint};
use psyche_store::Store;
use serde_json::{Value, json};
use std::{fs, path::Path};
use time::Duration;

fn run(dir: &Path, input: Vec<u8>, ok: bool) -> Value {
    let config = dir.join("psyche.toml");
    fs::write(&config,format!("schema_version = 'psyche.config.v1'\ndata_dir = '{}'\n[coven]\nsocket = 'local.sock'\nrequired_api_version = 'coven.daemon.v1'\n",dir.join("data").display())).unwrap();
    let out = assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
        .arg("--config")
        .arg(config)
        .arg("finite-inspect")
        .write_stdin(input)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), ok, "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    if !ok {
        assert_eq!(value, json!({"status":"unavailable"}));
    }
    value
}

fn fixture(dir: &Path) -> (Value, Vec<Value>, Sha256Digest) {
    let mut store = Store::open(&dir.join("data/psyche.sqlite3")).unwrap();
    let mut intent: Intent = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.intent.v1.json"
    ))
    .unwrap();
    let mut identity: IdentitySnapshot = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.identity_snapshot.v1.json"
    ))
    .unwrap();
    identity.snapshot_id = intent.familiar_snapshot_id.clone();
    let pin = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
    let mut terms = Terms {
        root: intent.intent_id.clone(),
        revision: 1.try_into().unwrap(),
        previous: None,
        principal: pin("principal"),
        familiar: pin("familiar"),
        criteria: pin("criteria"),
        scope: pin("scope"),
        triggers: pin("triggers"),
        checker: pin("checker"),
        freshness_seconds: 120.try_into().unwrap(),
        checks: 3.try_into().unwrap(),
        repairs: 1,
        response: Response::RequestAuthorization,
        start: intent.created_at,
        expiry: intent.created_at + Duration::days(1),
    };
    store
        .insert(&CanonicalDocument::IdentitySnapshot(identity.clone()))
        .unwrap();
    let mut chain = vec![];
    let mut results = vec![];
    for n in 1..=3 {
        if n > 1 {
            intent.intent_id = RecordId::parse_any(&format!("int_{n:026}")).unwrap();
            intent.created_at += Duration::seconds(1);
            terms.start = intent.created_at;
            terms.revision = n.try_into().unwrap();
            terms.checks = (u32::try_from(n).unwrap() + 3).try_into().unwrap();
        }
        intent
            .constraints
            .insert(CONSTRAINT.to_owned(), json!(terms));
        let key = fingerprint(&intent, &terms, &identity).unwrap();
        store
            .insert(&CanonicalDocument::Intent(intent.clone()))
            .unwrap();
        chain.push(json!({"intent":intent.intent_id,"fingerprint":key}));
        results.push(json!({"profile":"psyche.finite-readback.v1","status":"historical","fingerprint":key,"terms":terms}));
        if n < 3 {
            terms.previous = Some(key);
        }
    }
    identity.familiar_id = "familiar:different".to_owned();
    let altered = fingerprint(&intent, &terms, &identity).unwrap();
    (
        json!({"profile":"psyche.finite-readback.v1","chain":chain}),
        results,
        altered,
    )
}

#[test]
fn historical_prefixes_survive_restart_and_reveal_only_terms() {
    let dir = tempfile::tempdir().unwrap();
    let (mut request, expected, _) = fixture(dir.path());
    let db = dir.path().join("data/psyche.sqlite3");
    let before = fs::read(&db).unwrap();
    for result in expected.iter().rev() {
        let input = serde_json::to_vec(&request).unwrap();
        assert_eq!(&run(dir.path(), input.clone(), true), result);
        assert_eq!(&run(dir.path(), input, true), result);
        request["chain"].as_array_mut().unwrap().pop();
    }
    assert_eq!(fs::read(db).unwrap(), before);
}

#[test]
fn refuse_unbound_or_ambiguous_history() {
    let dir = tempfile::tempdir().unwrap();
    let (request, _, altered) = fixture(dir.path());
    let c = &request["chain"];
    for chain in [
        json!([]),
        json!([c[1], c[0]]),
        json!([c[0], c[2]]),
        json!([c[0], c[0]]),
        json!(vec![c[0].clone(); 33]),
    ] {
        let mut bad = request.clone();
        bad["chain"] = chain;
        run(dir.path(), serde_json::to_vec(&bad).unwrap(), false);
    }
    let mut bad = request.clone();
    bad["chain"][2]["fingerprint"] = json!(altered);
    run(dir.path(), serde_json::to_vec(&bad).unwrap(), false);
    let raw = request.to_string();
    for body in [
        raw.replace("v1", "v2"),
        raw.replace("\"intent\":", "\"intent\":\"private\",\"intent\":"),
        raw.replace("\"intent\":", "\"extra\":true,\"intent\":"),
        raw.replace("int_", "ids_"),
        format!("{raw}{{}}"),
        format!("{raw}{}", " ".repeat(16384)),
    ] {
        run(dir.path(), body.into_bytes(), false);
    }
}

#[test]
fn snapshot_does_not_mix_a_concurrent_insert_into_history() {
    use psyche_core::contracts::SchemaKind;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("data/psyche.sqlite3");
    let mut writer = Store::open(&path).unwrap();
    let intent: Intent = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.intent.v1.json"
    ))
    .unwrap();
    let id = intent.intent_id.clone();
    let visible = |reader: &Store| reader.load(SchemaKind::Intent, &id).unwrap().is_some();
    Store::inspect_existing(&path, |reader| {
        assert!(!visible(reader));
        writer.insert(&CanonicalDocument::Intent(intent)).unwrap();
        assert!(!visible(reader));
    })
    .unwrap()
    .unwrap();
    assert_eq!(Store::inspect_existing(&path, visible).unwrap(), Some(true));
}

#[test]
fn never_initialize_or_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let missing = tempfile::tempdir().unwrap();
    let (request, _, _) = fixture(dir.path());
    let bytes = serde_json::to_vec(&request).unwrap();
    run(missing.path(), bytes.clone(), false);
    assert!(!missing.path().join("data").exists());
    let db = dir.path().join("data/psyche.sqlite3");
    rusqlite::Connection::open(&db)
        .unwrap()
        .pragma_update(None, "user_version", 99999)
        .unwrap();
    let before = fs::read(&db).unwrap();
    run(dir.path(), bytes, false);
    assert_eq!(fs::read(db).unwrap(), before);
}
