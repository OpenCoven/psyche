#![allow(
    clippy::unwrap_used,
    reason = "fixture construction and child-process assertions in this integration test"
)]
//! The opt-in profile must refuse operator traffic before creating local state.
use std::fs;

#[test]
fn unprovisioned_bridge_refuses_before_creating_storage() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("psyche.toml");
    let data = temp.path().join("data");
    fs::write(&config, format!("schema_version = 'psyche.config.v1'\ndata_dir = '{}'\n[coven]\nsocket = 'local.sock'\nrequired_api_version = 'coven.daemon.v1'\n",data.display())).unwrap();
    let output = std::process::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
        .arg("--config")
        .arg(config)
        .args(["automation", "host-count"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["status"], "trust_unavailable");
    assert!(!data.exists());
}

#[cfg(unix)]
mod unix {
    #[cfg(target_os = "macos")]
    mod checker_finite;
    mod events;
    #[cfg(target_os = "macos")]
    mod pair;
    #[cfg(target_os = "macos")]
    mod protected;
    #[cfg(target_os = "macos")]
    mod rehearsal_history;
    mod role_catalog;
    mod role_review;
    use super::fs;
    use psyche_core::digest::canonical_bytes;
    use ring::signature::Ed25519KeyPair;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        path::{Path, PathBuf},
        process::{Child, Command, Output, Stdio},
        thread,
        time::{Duration, Instant},
    };
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    const BINDING: &str = "opencoven:coven-automations-authority-binding:v1";
    const INVOCATION: &str = "opencoven:coven-psyche-invocation:v1";
    const TERMINAL: &str = "opencoven:coven-automations-authority-receipt-evidence:v1";

    fn digest(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    fn digest_of(v: &Value) -> String {
        digest(&canonical_bytes(v).unwrap())
    }
    fn seal(v: &mut Value, domain: &str) {
        // The fixture seed is intentionally public. No production key material enters tests.
        let key = Ed25519KeyPair::from_seed_unchecked(&Sha256::digest(
            b"public synthetic OpenCoven paired automation v1 fixture",
        ))
        .unwrap();
        let obj = v.as_object_mut().unwrap();
        let mut integrity = obj.remove("integrity").unwrap();
        let mut auth = obj.remove("authentication").unwrap();
        let digest = Sha256::new()
            .chain_update(domain)
            .chain_update([0])
            .chain_update(canonical_bytes(v).unwrap())
            .finalize();
        let hex = format!("{digest:x}");
        integrity["value"] = json!(hex);
        auth["signedDigest"] = json!(hex);
        auth["signature"] = json!(
            key.sign(&digest)
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        v["integrity"] = integrity;
        v["authentication"] = auth;
    }
    fn packet_sign(packet: &mut Value) {
        seal(&mut packet["executionBinding"], BINDING);
        let b = &packet["executionBinding"];
        let mut i = packet["invocation"].clone();
        for k in [
            "automationId",
            "automationRevision",
            "definitionDigest",
            "occurrenceId",
            "occurrenceFenceGeneration",
            "runId",
            "attemptId",
            "attemptNumber",
        ] {
            i[k] = b["base"][k].clone();
        }
        i["invocationKey"] = b["base"]["adoptionKey"].clone();
        i["bindingDigest"] = json!(format!(
            "sha256:{}",
            b["integrity"]["value"].as_str().unwrap()
        ));
        i["requestDigest"] = json!(format!("sha256:{}", digest_of(&packet["request"])));
        seal(&mut i, INVOCATION);
        packet["invocation"] = i;
    }
    fn timestamp(at: OffsetDateTime) -> String {
        let seconds = at.replace_nanosecond(0).unwrap().format(&Rfc3339).unwrap();
        format!("{}.{:03}Z", seconds.trim_end_matches('Z'), at.millisecond())
    }
    enum Reply {
        Live,
        Expired,
        WrongNonce,
        OtherRequest,
        WithholdAndRecord(PathBuf),
        Replay(Value),
    }
    fn authorize(i: &Value, nonce: &Value, reply: Reply) -> Option<Value> {
        if let Reply::Replay(v) = reply {
            return Some(v);
        }
        let mut permit = json!({"profile":"coven.psyche.host-admission.v1","audience":"psyche.automation.v1","producerInstance":i["producerInstance"],"invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],"bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",i["integrity"]["value"].as_str().unwrap()),"nonce":nonce,"issuedAt":timestamp(OffsetDateTime::now_utc()),"integrity":i["integrity"],"authentication":i["authentication"]});
        match reply {
            Reply::Expired => {
                permit["issuedAt"] = json!(timestamp(
                    OffsetDateTime::now_utc() - time::Duration::seconds(11)
                ))
            }
            Reply::WrongNonce => permit["nonce"] = json!("00".repeat(32)),
            Reply::OtherRequest => {
                permit["requestDigest"] = json!(format!("sha256:{}", "11".repeat(32)))
            }
            _ => {}
        }
        seal(&mut permit, "opencoven:coven-psyche-host-admission:v1");
        if let Reply::WithholdAndRecord(path) = reply {
            fs::write(path, canonical_bytes(&permit).unwrap()).unwrap();
            None
        } else {
            Some(permit)
        }
    }
    /// How the fixture producer answers one worker assignment's admission challenge.
    // Lanes run only on macOS, so only its tests construct the refusals.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Lane {
        Admit,
        /// The producer decided against this assignment, as it does after an owner stop.
        Withhold,
        Expired,
        WrongNonce,
        OtherRole,
        OtherAssignment,
        OtherDependency,
        OtherExecution,
        /// A correctly signed reservation permit for the same nonce.
        ReservationPermit,
        /// The right fields under the reservation permit's signing domain.
        ReservationDomain,
        /// The admission the producer already issued to the digest lane.
        ReplayFirst,
    }
    fn admit_worker(i: &Value, frame: &Value, lane: Lane, first: &Option<Value>) -> Option<Value> {
        let digest = |fill: &str| json!(format!("sha256:{}", fill.repeat(32)));
        let mut permit = json!({"profile":"coven.psyche.worker-admission.v1","audience":"psyche.automation.v1","producerInstance":i["producerInstance"],"invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],"bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",i["integrity"]["value"].as_str().unwrap()),"executionId":frame["executionId"],"role":frame["role"],"assignmentDigest":frame["assignmentDigest"],"dependency":frame["dependency"],"nonce":frame["nonce"],"issuedAt":timestamp(OffsetDateTime::now_utc()),"integrity":i["integrity"],"authentication":i["authentication"]});
        let mut domain = "opencoven:coven-psyche-worker-admission:v1";
        match lane {
            Lane::Admit => {}
            Lane::Withhold => return None,
            Lane::ReplayFirst => return first.clone(),
            Lane::ReservationPermit => {
                return authorize(i, &frame["nonce"], Reply::Live);
            }
            Lane::ReservationDomain => domain = "opencoven:coven-psyche-host-admission:v1",
            Lane::Expired => {
                permit["issuedAt"] = json!(timestamp(
                    OffsetDateTime::now_utc() - time::Duration::seconds(11)
                ))
            }
            Lane::WrongNonce => permit["nonce"] = json!("00".repeat(32)),
            Lane::OtherRole => {
                permit["role"] = json!(if frame["role"] == "digest" {
                    "verifier"
                } else {
                    "digest"
                })
            }
            Lane::OtherAssignment => permit["assignmentDigest"] = digest("11"),
            Lane::OtherDependency => {
                permit["dependency"] = if frame["dependency"].is_null() {
                    digest("22")
                } else {
                    Value::Null
                }
            }
            Lane::OtherExecution => {
                permit["executionId"] = json!("psyche-execution:01M8XMMA0VWCYW365SMG2NCYE5")
            }
        }
        seal(&mut permit, domain);
        Some(permit)
    }
    /// What the fixture producer writes, unasked, right after admitting a lane (#99 row 15).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum StopLine {
        None,
        /// The signed stop of exactly the admitted worker.
        Valid,
        /// The right fields under the worker admission signing domain.
        AdmissionDomain,
        OtherAssignment,
        OtherRole,
        OtherExecution,
        WrongNonce,
        Expired,
        /// The worker's own admission permit, sent again.
        AdmissionPermit,
        Garbage,
    }
    fn stop_worker(i: &Value, frame: &Value, line: StopLine) -> Option<String> {
        let mut stop = json!({"profile":"coven.psyche.worker-stop.v1","audience":"psyche.automation.v1","producerInstance":i["producerInstance"],"invocationKey":i["invocationKey"],"attemptId":i["attemptId"],"requestDigest":i["requestDigest"],"bindingDigest":i["bindingDigest"],"invocationDigest":format!("sha256:{}",i["integrity"]["value"].as_str().unwrap()),"executionId":frame["executionId"],"role":frame["role"],"assignmentDigest":frame["assignmentDigest"],"nonce":frame["nonce"],"issuedAt":timestamp(OffsetDateTime::now_utc()),"integrity":i["integrity"],"authentication":i["authentication"]});
        let mut domain = "opencoven:coven-psyche-worker-stop:v1";
        match line {
            StopLine::None => return None,
            StopLine::Valid => {}
            StopLine::Garbage => return Some("{\"status\":\"stop\"}".to_owned()),
            StopLine::AdmissionPermit => {
                return admit_worker(i, frame, Lane::Admit, &None).map(|v| v.to_string());
            }
            StopLine::AdmissionDomain => domain = "opencoven:coven-psyche-worker-admission:v1",
            StopLine::OtherAssignment => {
                stop["assignmentDigest"] = json!(format!("sha256:{}", "11".repeat(32)))
            }
            StopLine::OtherRole => {
                stop["role"] = json!(if frame["role"] == "digest" {
                    "verifier"
                } else {
                    "digest"
                })
            }
            StopLine::OtherExecution => {
                stop["executionId"] = json!("psyche-execution:01M8XMMA0VWCYW365SMG2NCYE5")
            }
            StopLine::WrongNonce => stop["nonce"] = json!("00".repeat(32)),
            StopLine::Expired => {
                stop["issuedAt"] = json!(timestamp(
                    OffsetDateTime::now_utc() - time::Duration::seconds(11)
                ))
            }
        }
        seal(&mut stop, domain);
        Some(stop.to_string())
    }
    struct ExchangeChild {
        child: Child,
        stdout: thread::JoinHandle<Vec<u8>>,
    }
    impl ExchangeChild {
        fn wait_with_output(self) -> std::io::Result<Output> {
            let mut out = self.child.wait_with_output()?;
            out.stdout = self.stdout.join().unwrap();
            Ok(out)
        }
    }
    struct Case {
        dir: tempfile::TempDir,
        config: PathBuf,
        pin: Value,
        receipt: Value,
        /// The producer's answers to the digest and verifier admission challenges.
        lanes: std::cell::Cell<[Lane; 2]>,
        /// Every worker admission challenge the last `adopt` sent, in order.
        asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        /// What the producer writes right after admitting the digest and verifier lanes.
        stops: std::cell::Cell<[StopLine; 2]>,
    }

    // Slow disk syncs during store creation can consume the ten-second admission
    // permit. Keep Linux admission fixtures in memory when available. The store
    // crash tests still use their own directories.
    fn fixture_dir() -> tempfile::TempDir {
        #[cfg(target_os = "linux")]
        if let Ok(dir) = tempfile::tempdir_in("/dev/shm") {
            return dir;
        }
        tempfile::tempdir().unwrap()
    }

    impl Case {
        fn new() -> Self {
            let dir = fixture_dir();
            let config = dir.path().join("psyche.toml");
            let f: Value = serde_json::from_slice(include_bytes!(
                "../../psyche-coven/tests/fixtures/automation/paired.json"
            ))
            .unwrap();
            let mut receipt = f["receipt"].clone();
            let now = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
            let at = |n: i64| json!((now + time::Duration::seconds(n)).format(&Rfc3339).unwrap());
            let b = &mut receipt["packet"]["executionBinding"];
            b["decisionTimestamp"] = at(-1);
            for k in ["verifiedAt", "revocation", "retirement"] {
                if k == "verifiedAt" {
                    b["familiar"][k] = at(-1)
                } else {
                    b["familiar"][k]["checkedAt"] = at(-1)
                }
            }
            b["familiar"]["validTime"] = json!({"notBefore":at(-60),"notAfter":at(300)});
            b["authorization"]["issuedAt"] = at(-60);
            b["authorization"]["validFrom"] = at(-60);
            b["authorization"]["validUntil"] = at(300);
            receipt["baseReceipt"]["producedAt"] = at(0);
            packet_sign(&mut receipt["packet"]);
            let mut pin = f["pin"].clone();
            pin["validFrom"] = at(-600);
            let case = Self {
                dir,
                config,
                pin,
                receipt,
                lanes: std::cell::Cell::new([Lane::Admit; 2]),
                asked: Default::default(),
                stops: std::cell::Cell::new([StopLine::None; 2]),
            };
            case.write_config(&case.pin);
            case
        }
        fn write_config(&self, pin: &Value) {
            let mut public = pin.clone();
            public.as_object_mut().unwrap().retain(|_, v| !v.is_null());
            let config = json!({"schema_version":"psyche.config.v1","data_dir":self.dir.path().join("data"),"coven":{"socket":"local.sock","required_api_version":"coven.daemon.v1"},"extensions":{"psyche.automation.v1":{"pins":[public]}}});
            fs::write(&self.config, toml::to_string(&config).unwrap()).unwrap();
        }
        fn file(&self, name: &str, v: &Value) -> PathBuf {
            let p = self.dir.path().join(name);
            fs::write(&p, canonical_bytes(v).unwrap()).unwrap();
            p
        }
        fn spawn(&self, cmd: &str, file: Option<&Path>) -> ExchangeChild {
            self.spawn_with(cmd, file, (cmd == "adopt").then_some(Reply::Live))
        }
        fn spawn_with(
            &self,
            cmd: &str,
            file: Option<&Path>,
            reply: Option<Reply>,
        ) -> ExchangeChild {
            let mut c = Command::new(assert_cmd::cargo::cargo_bin!("psyche"));
            c.env("TOKIO_WORKER_THREADS", "1")
                .arg("--config")
                .arg(&self.config)
                .args(["automation", cmd]);
            if let Some(p) = file {
                c.arg(if cmd == "verify" {
                    "--receipt"
                } else {
                    "--packet"
                })
                .arg(p);
            }
            if reply.is_some() {
                c.arg("--live");
            }
            let mut child = c
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let stream = child.stdout.take().unwrap();
            let mut input = child.stdin.take().unwrap();
            let file = file.map(Path::to_owned);
            let lanes = self.lanes.get();
            let stops = self.stops.get();
            let asked = self.asked.clone();
            asked.lock().unwrap().clear();
            let stdout = thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut frame = Vec::new();
                let mut reply = reply;
                let mut issued: Vec<Value> = Vec::new();
                let mut stop = None;
                // The producer answers the reservation challenge, then one challenge per
                // worker assignment. Any other frame is the report.
                loop {
                    frame.clear();
                    reader.read_until(b'\n', &mut frame).unwrap();
                    let Ok(v) = serde_json::from_slice::<Value>(&frame) else {
                        break;
                    };
                    let answer = if v["status"] == "admission_challenge" {
                        let Some(reply) = reply.take() else { break };
                        let packet: Value =
                            serde_json::from_slice(&fs::read(file.as_ref().unwrap()).unwrap())
                                .unwrap();
                        authorize(&packet["invocation"], &v["nonce"], reply)
                    } else if v["status"] == "worker_admission_challenge" {
                        let packet: Value =
                            serde_json::from_slice(&fs::read(file.as_ref().unwrap()).unwrap())
                                .unwrap();
                        let index = asked.lock().unwrap().len().min(1);
                        let lane = lanes[index];
                        asked.lock().unwrap().push(v.clone());
                        stop = stop_worker(&packet["invocation"], &v, stops[index]);
                        let permit =
                            admit_worker(&packet["invocation"], &v, lane, &issued.first().cloned());
                        issued.extend(permit.clone());
                        permit
                    } else {
                        break;
                    };
                    frame.clear();
                    let Some(permit) = answer else { break };
                    // A child that already refused has closed its input.
                    let _ = writeln!(input, "{permit}").and_then(|()| input.flush());
                    // The producer stops the admitted worker while it runs.
                    if let Some(line) = stop.take() {
                        let _ = writeln!(input, "{line}").and_then(|()| input.flush());
                    }
                }
                drop(input);
                reader.read_to_end(&mut frame).unwrap();
                frame
            });
            ExchangeChild { child, stdout }
        }
        fn call(&self, cmd: &str, file: Option<&Path>) -> Value {
            report(self.spawn(cmd, file).wait_with_output().unwrap())
        }
        fn events(&self, packet: &Path, query: &Value) -> Value {
            self.events_file(packet, &self.file("query.json", query))
        }
        fn events_file(&self, packet: &Path, query: &Path) -> Value {
            let output = Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
                .arg("--config")
                .arg(&self.config)
                .args(["automation", "events", "--packet"])
                .arg(packet)
                .arg("--query")
                .arg(query)
                .output()
                .unwrap();
            let page: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
                panic!(
                    "no event response: {}",
                    String::from_utf8_lossy(&output.stderr)
                )
            });
            assert_eq!(
                output.status.success(),
                page["profile"] == "psyche.automation.events.page.v1",
                "{page}"
            );
            page
        }
        fn count(&self) -> u64 {
            self.call("host-count", None)["count"].as_u64().unwrap()
        }
        fn settle(&self, result: &Value) -> Value {
            self.settle_with(result, None)
        }
        /// Signs a terminal receipt whose base receipt carries the given outcome.
        fn settle_with(&self, result: &Value, outcome: Option<&Value>) -> Value {
            let mut receipt = self.receipt.clone();
            receipt["result"] = result.clone();
            let r = &mut receipt["baseReceipt"];
            r["producedAt"] = json!(timestamp(OffsetDateTime::now_utc()));
            if let Some(outcome) = outcome {
                r["outcome"] = outcome.clone();
            }
            let mut integrity = r.as_object_mut().unwrap().remove("integrity").unwrap();
            r["resultDigest"]["value"] = json!(digest_of(result));
            integrity["value"] = json!(digest_of(r));
            r["integrity"] = integrity;
            let b = receipt["packet"]["executionBinding"].clone();
            let base_hash = receipt["baseReceipt"]["integrity"]["value"].clone();
            let e = &mut receipt["receiptEvidence"];
            e["baseReceiptDigest"]["value"] = base_hash;
            e["bindingDigest"] = b["integrity"].clone();
            e["decisionTimestamp"] = b["decisionTimestamp"].clone();
            for (key, value) in e["runtime"].as_object_mut().unwrap() {
                *value = b["runtime"][key].clone();
            }
            for k in ["validTime", "verifiedAt", "revocation", "retirement"] {
                e["familiar"][k] = b["familiar"][k].clone();
            }
            seal(e, TERMINAL);
            receipt
        }
    }
    fn report(out: Output) -> Value {
        let v: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("no JSON report: {}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(
            out.status.success(),
            matches!(
                v["status"].as_str(),
                Some(
                    "verified"
                        | "result_available"
                        | "observed"
                        | "applied"
                        | "pending"
                        | "reserved"
                        | "closed"
                )
            ),
            "{v}"
        );
        v
    }
    #[test]
    fn retention_report_requires_opt_in_and_reopens_after_disabling_it() {
        let mut c = Case::new();
        let descriptor = json!({"profile":"coven.psyche.invocation.v1","runtime":"psyche","operation":"retention-report","maxTextBytes":4096,"capabilities":["analysis.read"],"inputPath":"retention.txt"});
        let packet = &mut c.receipt["packet"];
        packet["request"] = json!({"operation":"retention-report","text":"Project: Control\nRequired retention: 17 days\nConfigured retention: 12 days\n"});
        let rt = &mut packet["executionBinding"]["runtime"];
        rt["descriptorVersion"] = json!("retention-report.1");
        rt["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
        packet_sign(packet);
        c.receipt["receiptEvidence"]["runtime"]["descriptorVersion"] = json!("retention-report.1");
        c.receipt["receiptEvidence"]["runtime"]["descriptorDigest"]["value"] =
            json!(digest_of(&descriptor));
        let p = c.file("packet.json", &c.receipt["packet"]);
        let unread_query = c.dir.path().join("unread-query.json");
        assert_eq!(
            c.events_file(&p, &unread_query),
            json!({"status":"unsupported_event_profile"})
        );
        assert_eq!(
            c.call("host-count", None)["operationDescriptors"],
            json!(["sha256-text.1"])
        );
        assert_eq!(c.call("adopt", Some(&p))["status"], "admissions_disabled");
        assert_eq!(c.count(), 0);
        let mut config: toml::Value =
            toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        config["extensions"]["psyche.automation.v1"]
            .as_table_mut()
            .unwrap()
            .insert("allowRetentionReport".into(), true.into());
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(
            c.call("host-count", None)["operationDescriptors"],
            json!(["sha256-text.1", "retention-report.1"])
        );
        let first = c.call("adopt", Some(&p));
        assert_eq!(
            first["result"]["report"],
            "Required retention: 17 days\nConfigured retention: 12 days\nRetention shortfall: 5 days\n"
        );
        let receipt = c.file("receipt.json", &c.settle(&first["result"]));
        c.write_config(&c.pin);
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn single_digest_settlement_ignores_unrelated_protected_storage() {
        let c = Case::new();
        let p = c.file("original.json", &c.receipt["packet"]);
        let pair = c.call("adopt", Some(&p));
        assert_eq!(pair["status"], "result_available");
        fs::write(
            c.dir.path().join("data/automation-protected-step.sqlite3"),
            b"unrelated unavailable opt-in state",
        )
        .unwrap();
        let receipt = c.file("receipt.json", &c.settle(&pair["result"]));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    }

    fn pair_packet(case: &Case, enrollment: Value) -> Value {
        let profile = "coven.psyche.two-lane-digest.v1";
        let descriptor = json!({
            "profile": profile, "runtime": "psyche", "operation": "sha256-then-verify",
            "maxTextBytes": 4096,
            "workers": [
                {"role": "digest", "enrollment": enrollment["digest"],
                 "capabilities": ["analysis.read"],
                 "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                             "access": "read", "recursive": false}]},
                {"role": "verifier", "enrollment": enrollment["verifier"],
                 "capabilities": [], "scopes": []}
            ]
        });
        let mut packet = case.receipt["packet"].clone();
        packet["request"]["profile"] = json!(profile);
        packet["request"]["operation"] = json!("sha256-then-verify");
        packet["invocation"]["profile"] = json!(profile);
        packet["invocation"]["workerEnrollment"] = enrollment;
        let runtime = &mut packet["executionBinding"]["runtime"];
        runtime["descriptorVersion"] = json!("sha256-then-verify.1");
        runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
        packet_sign(&mut packet);

        packet
    }

    #[cfg(target_os = "macos")]
    fn database_snapshot(source: &Path, dest: &Path) {
        use std::os::unix::fs::PermissionsExt;
        rusqlite::Connection::open(source)
            .unwrap()
            .execute("VACUUM INTO ?", [dest.to_str().unwrap()])
            .unwrap();
        fs::set_permissions(dest, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[cfg(target_os = "macos")]
    fn configured_pair(c: &Case) -> (Value, Value) {
        let digest_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-digest-worker"));
        let verifier_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-verifier-worker"));
        let enrollment = json!({
            "digest":{"id":"test:digest","executableDigest": format!("sha256:{}",digest(&fs::read(digest_path).unwrap()))},
            "verifier":{"id":"test:verifier","executableDigest":format!("sha256:{}",digest(&fs::read(verifier_path).unwrap()))}
        });
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"]["psyche.automation.two-lane.v1"] = json!({"enrollment":enrollment,"digestExecutable":digest_path,"verifierExecutable":verifier_path});
        conf["extensions"]["psyche.automation.protected-step.v1"] = json!({"enabled":true});
        (conf, pair_packet(c, enrollment))
    }

    #[cfg(target_os = "macos")]
    const OUTCOME_PROFILE: &str = "coven.psyche.two-lane-digest.v2";
    #[cfg(target_os = "macos")]
    const ORIGINAL_KEY: &str = "psyche.automation.two-lane.v1";
    #[cfg(target_os = "macos")]
    const OUTCOME_KEY: &str = "psyche.automation.two-lane.v2";

    #[cfg(target_os = "macos")]
    fn text_digest(text: &str) -> String {
        format!("sha256:{}", digest(text.as_bytes()))
    }

    /// The diagnostic worker is an example target, so no package installs it. A default
    /// `cargo test` builds it beside the tests. Naming one test target skips examples, and
    /// naming the example under `cargo test` compiles a test harness in its place.
    #[cfg(target_os = "macos")]
    fn fault_worker() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        let path = test
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("examples/psyche-fault-worker");
        assert!(
            path.is_file(),
            "build the diagnostic worker first: cargo build --locked -p psyche-cli --example psyche-fault-worker"
        );
        path
    }

    /// Enrolls the installed digest worker and the given verifier under one profile's key.
    #[cfg(target_os = "macos")]
    fn enroll(c: &Case, key: &str, digest_path: &Path, verifier_path: &Path) -> Value {
        let pin = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
        let enrollment = json!({
            "digest": {"id": "test:digest", "executableDigest": pin(digest_path)},
            "verifier": {"id": "test:verifier", "executableDigest": pin(verifier_path)}
        });
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"][key] = json!({"enrollment": enrollment, "digestExecutable": digest_path, "verifierExecutable": verifier_path});
        conf["extensions"]["psyche.automation.protected-step.v1"] = json!({"enabled": true});
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        enrollment
    }

    #[cfg(target_os = "macos")]
    fn installed_workers() -> (&'static Path, &'static Path) {
        (
            Path::new(assert_cmd::cargo::cargo_bin!("psyche-digest-worker")),
            Path::new(assert_cmd::cargo::cargo_bin!("psyche-verifier-worker")),
        )
    }

    #[cfg(target_os = "macos")]
    fn outcome_packet(case: &Case, enrollment: &Value, text: &str, expected: &str) -> Value {
        let descriptor = json!({
            "profile": OUTCOME_PROFILE, "runtime": "psyche", "operation": "sha256-then-verify",
            "maxTextBytes": 4096,
            "workers": [
                {"role": "digest", "enrollment": enrollment["digest"],
                 "capabilities": ["analysis.read"],
                 "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                             "access": "read", "recursive": false}]},
                {"role": "verifier", "enrollment": enrollment["verifier"],
                 "capabilities": [], "scopes": []}
            ]
        });
        let mut packet = case.receipt["packet"].clone();
        packet["request"] = json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify",
                                   "text": text, "expectedDigest": expected});
        packet["invocation"]["profile"] = json!(OUTCOME_PROFILE);
        packet["invocation"]["workerEnrollment"] = enrollment.clone();
        let runtime = &mut packet["executionBinding"]["runtime"];
        runtime["descriptorVersion"] = json!("sha256-then-verify.2");
        runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
        packet_sign(&mut packet);
        packet
    }

    fn pair_count(c: &Case, profile: Option<&str>) -> Value {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin!("psyche"));
        command
            .arg("--config")
            .arg(&c.config)
            .args(["automation", "pair-host-count"]);
        if let Some(profile) = profile {
            command.args(["--profile", profile]);
        }
        report(command.output().unwrap())
    }

    /// Roles with a retained terminal observation, read independently of the runtime.
    #[cfg(target_os = "macos")]
    fn retained_roles(data: &Path) -> Vec<String> {
        let db = rusqlite::Connection::open_with_flags(
            data.join("automation-pair-host.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = db
            .prepare("SELECT role FROM results ORDER BY role")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[cfg(target_os = "macos")]
    fn failed_outcome() -> Value {
        json!({
            "disposition": "failed",
            "partialFailures": [
                {"step": "verifier", "reason": "expectation_mismatch", "recovered": false}
            ],
            "recoveryDisposition": "not_required"
        })
    }

    #[cfg(target_os = "macos")]
    fn finite_agreement(
        c: &Case,
        scope: &mut psyche_runtime::automation::checker::Scope,
        owner: Option<&psyche_runtime::finite::OwnerSubject>,
    ) -> psyche_runtime::finite::Agreement {
        use psyche_core::{
            contracts::{CanonicalDocument, IdentitySnapshot, Intent},
            digest::Sha256Digest,
            id::RecordId,
        };
        use psyche_runtime::finite::{Agreement, Response, Terms, fingerprint};
        use psyche_store::Store;

        let mut intent: Intent = serde_json::from_str(include_str!(
            "../../psyche-core/tests/fixtures/vectors/psyche.intent.v1.json"
        ))
        .unwrap();
        intent.intent_id = RecordId::parse_any("int_00000000000000000000000174").unwrap();
        intent.familiar_snapshot_id =
            RecordId::parse_any("ids_00000000000000000000000174").unwrap();
        intent.requested_outcome = "Local first run works without an account".to_owned();
        let mut identity: IdentitySnapshot = serde_json::from_str(include_str!(
            "../../psyche-core/tests/fixtures/vectors/psyche.identity_snapshot.v1.json"
        ))
        .unwrap();
        identity.snapshot_id = intent.familiar_snapshot_id.clone();
        if let Some(subject) = owner {
            intent.principal_id = subject.dispatch.principal.clone();
            identity.familiar_id = subject.dispatch.root.clone();
            identity.declaration_digest = subject.dispatch.declaration.clone();
            intent
                .constraints
                .insert(psyche_runtime::finite::SUBJECT.into(), json!(subject));
        }
        identity.principal_id = intent.principal_id.clone();
        let terms = Terms {
            root: intent.intent_id.clone(),
            revision: 1.try_into().unwrap(),
            previous: None,
            principal: scope.principal.clone(),
            familiar: owner.map_or_else(|| scope.familiar.clone(), |s| s.pin().unwrap()),
            criteria: scope.criteria.clone(),
            scope: scope.boundaries.clone(),
            triggers: Sha256Digest::from_raw_bytes(b"compatibility premise"),
            checker: scope.workers.clone(),
            freshness_seconds: scope.max_age_seconds,
            checks: 3.try_into().unwrap(),
            repairs: 1,
            response: Response::RequestAuthorization,
            start: intent.created_at,
            expiry: intent.created_at + time::Duration::days(365),
        };
        intent.constraints.insert(
            psyche_runtime::finite::CONSTRAINT.to_owned(),
            serde_json::to_value(&terms).unwrap(),
        );
        let accepted = fingerprint(&intent, &terms, &identity).unwrap();
        scope.agreement = accepted.clone();
        let mut store = Store::open(&c.dir.path().join("finite/psyche.sqlite3")).unwrap();
        store
            .insert(&CanonicalDocument::IdentitySnapshot(identity))
            .unwrap();
        store
            .insert(&CanonicalDocument::Intent(intent.clone()))
            .unwrap();
        Agreement::reopen(&store, &intent.intent_id, &accepted, None).unwrap()
    }

    #[cfg(target_os = "macos")]
    fn installed_check(
        expected_text: &'static str,
        owner: Option<psyche_runtime::finite::OwnerSubject>,
    ) -> impl Fn(
        u32,
        &str,
        Option<Value>,
    ) -> (
        psyche_runtime::finite::Agreement,
        psyche_runtime::automation::checker::Historical,
        psyche_runtime::automation::checker::Registration,
        Value,
    ) {
        use psyche_core::digest::{Sha256Digest, digest as commitment};
        use psyche_runtime::automation::checker::{Registration, Scope, reopen};

        let familiar = Case::new().receipt["packet"]["executionBinding"]["familiar"].clone();
        let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
        move |id: u32, text: &str, decision: Option<Value>| {
            let mut c = Case::new();
            let (digest_path, verifier_path) = installed_workers();
            let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
            fs::write(c.dir.path().join("psyche-input.txt"), text).unwrap();
            let expected = text_digest(expected_text);
            let mut packet = outcome_packet(&c, &enrollment, text, &expected);
            let binding = &mut packet["executionBinding"];
            let mut familiar = familiar.clone();
            if owner.is_some() {
                familiar["embodimentBindingId"] = json!(format!("embodiment:check-{id}"));
                familiar["embodimentDigest"]["value"] = json!(digest(&id.to_be_bytes()));
            }
            binding["familiar"] = familiar.clone();
            binding["decisionTimestamp"] =
                decision.unwrap_or_else(|| json!(timestamp(OffsetDateTime::now_utc())));
            binding["base"]["adoptionKey"] = json!(format!("adopt:check-{id}"));
            binding["base"]["attemptId"] = json!(format!("attempt.check-{id}"));
            for field in ["baseReceipt", "receiptEvidence"] {
                c.receipt[field]["attemptId"] = binding["base"]["attemptId"].clone();
                c.receipt[field]["receiptId"] = json!(format!("receipt.check-{id}"));
            }
            packet_sign(&mut packet);
            let mut scope = Scope {
                packet: commitment(&packet).unwrap(),
                principal: commitment(&(
                    "psyche.automation.v1",
                    &packet["executionBinding"]["principal"],
                ))
                .unwrap(),
                familiar: commitment(&familiar).unwrap(),
                agreement: hash("pending"),
                boundaries: hash("local:1"),
                criteria: hash("exact-bytes:1"),
                dependencies: hash("config:1"),
                target: hash("project:psyche-input.txt:1"),
                artifact: hash(text),
                expected: Sha256Digest::parse(&expected).unwrap(),
                workers: commitment(&enrollment).unwrap(),
                max_age_seconds: 600.try_into().unwrap(),
            };
            let agreement = finite_agreement(&c, &mut scope, owner.as_ref());
            c.receipt["packet"] = packet.clone();
            let adopted = c.call("adopt", Some(&c.file("check.json", &packet)));
            assert_eq!(adopted["status"], "result_available", "{adopted}");
            let failure = (scope.artifact != scope.expected).then(failed_outcome);
            let terminal = c.settle_with(&adopted["result"], failure.as_ref());
            let verified = c.call("verify", Some(&c.file("receipt.json", &terminal)));
            assert_eq!(verified["status"], "verified", "{verified}");
            let config = psyche_config::load_path(&c.config).unwrap();
            let history = reopen(&config, &canonical_bytes(&terminal).unwrap()).unwrap();
            let registration = Registration {
                scope,
                execution: adopted["executionId"].as_str().unwrap().to_owned(),
                receipt: verified["receiptId"].as_str().unwrap().to_owned(),
                terminal: commitment(&terminal).unwrap(),
            };
            (
                agreement,
                history,
                registration,
                terminal["baseReceipt"]["producedAt"].clone(),
            )
        }
    }

    #[cfg(target_os = "macos")]
    fn repeated_subject() -> psyche_runtime::finite::OwnerSubject {
        use psyche_core::digest::Sha256Digest;
        use psyche_runtime::finite::{DispatchIdentity, OwnerSubject};
        let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
        OwnerSubject {
            dispatch: DispatchIdentity {
                principal: "principal:val".into(),
                proof: "proof:principal-session-1".into(),
                audience: "psyche.automation.v1".into(),
                automation: "daily-notes".into(),
                revision: 4,
                definition: Sha256Digest::parse(&format!("sha256:{}", "1".repeat(64))).unwrap(),
                root: "familiar:charm".into(),
                identity: "revision:charm-42".into(),
                declaration: Sha256Digest::parse(&format!("sha256:{}", "5".repeat(64))).unwrap(),
                policy: "familiar-freshness:1".into(),
                ceiling: 300,
            },
            generation: 5.try_into().unwrap(),
            bundle: hash("bundle"),
            restrictions: hash("restrictions"),
        }
    }
}
#[cfg(not(unix))]
#[test]
fn packet_transport_explicitly_refuses_unsupported_platform() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("psyche.toml");
    let mut pin = serde_json::from_slice::<serde_json::Value>(include_bytes!(
        "../../psyche-coven/tests/fixtures/automation/paired.json"
    ))
    .unwrap()["pin"]
        .clone();
    pin.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    fs::write(&config,toml::to_string(&serde_json::json!({"schema_version":"psyche.config.v1","data_dir":root.path().join("data"),"coven":{"socket":"local","required_api_version":"coven.daemon.v1"},"extensions":{"psyche.automation.v1":{"pins":[pin]}}})).unwrap()).unwrap();
    let output = std::process::Command::new(assert_cmd::cargo::cargo_bin!("psyche"))
        .arg("--config")
        .arg(config)
        .args(["automation", "lookup", "--packet", "device"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["status"],
        "unsupported_platform"
    );
}
