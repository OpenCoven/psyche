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
    mod rehearsal_history;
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

    const ROLE_PROFILE: &str = "coven.psyche.role-catalog.v1";
    #[cfg(target_os = "macos")]
    const ROLE_KEY: &str = "psyche.automation.role-catalog.v1";
    const CATALOG_V1: &str =
        "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e";
    /// Pin of the admitted pair for enrollments `test:digest` and `test:verifier`. Executable
    /// digests are not part of an admitted set, so it holds for any worker build.
    #[cfg(target_os = "macos")]
    const ADMITTED: &str =
        "sha256:d61525bc21a87ff2f0508f8da64516935e35c0c5c34436bd392ec97c610a15b8";

    /// A catalog v1 enrollment of one digest and one verifier worker.
    fn role_enrollment(digest: &str, verifier: &str) -> Value {
        json!({"catalogDigest": CATALOG_V1, "workers": [
            {"role": "digest", "id": "test:digest", "executableDigest": digest, "familiarRestriction": "unrestricted"},
            {"role": "verifier", "id": "test:verifier", "executableDigest": verifier, "familiarRestriction": "unrestricted"}
        ]})
    }

    /// A signed `coven.psyche.role-catalog.v1` packet for catalog v1 (#127, M4b).
    fn role_catalog_packet(case: &Case, enrollment: &Value) -> Value {
        let lane = |role: &str| {
            let worker = enrollment["workers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["role"] == role)
                .unwrap();
            json!({"id": worker["id"], "executableDigest": worker["executableDigest"]})
        };
        let descriptor = json!({
            "profile": ROLE_PROFILE, "runtime": "psyche", "operation": "sha256-then-verify",
            "maxTextBytes": 4096, "catalogDigest": CATALOG_V1,
            "workers": [
                {"role": "digest", "enrollment": lane("digest"),
                 "capabilities": ["analysis.read"],
                 "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                             "access": "read", "recursive": false}]},
                {"role": "verifier", "enrollment": lane("verifier"),
                 "capabilities": [], "scopes": []}
            ]
        });
        let mut packet = case.receipt["packet"].clone();
        let text = packet["request"]["text"].clone();
        packet["request"] = json!({"profile": ROLE_PROFILE, "operation": "sha256-then-verify",
            "text": text, "catalogDigest": CATALOG_V1});
        packet["invocation"]["profile"] = json!(ROLE_PROFILE);
        packet["invocation"]["workerEnrollment"] = enrollment.clone();
        let runtime = &mut packet["executionBinding"]["runtime"];
        runtime["descriptorVersion"] = json!("role-catalog.1");
        runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
        packet_sign(&mut packet);
        packet
    }

    #[test]
    fn an_unenrolled_host_refuses_a_role_catalog_packet_before_any_storage() {
        let c = Case::new();
        let executable = |n: char| format!("sha256:{}", n.to_string().repeat(64));
        let packet = role_catalog_packet(&c, &role_enrollment(&executable('a'), &executable('b')));
        let p = c.file("packet.json", &packet);
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        assert_eq!(c.call("lookup", Some(&p))["status"], "not_found");
        assert_eq!(
            pair_count(&c, Some(ROLE_PROFILE))["status"],
            "trust_unavailable"
        );
        assert!(!c.dir.path().join("data").exists());
    }

    const REVIEW_PROFILE: &str = "coven.psyche.role-catalog.v2";
    const CATALOG_V2: &str =
        "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1";

    /// A catalog v2 enrollment of one implementer and one reviewer worker.
    fn review_enrollment(implementer: &str, reviewer: &str) -> Value {
        json!({"catalogDigest": CATALOG_V2, "workers": [
            {"role": "implementer", "id": "test:implementer", "executableDigest": implementer, "familiarRestriction": "unrestricted"},
            {"role": "reviewer", "id": "test:reviewer", "executableDigest": reviewer, "familiarRestriction": "unrestricted"}
        ]})
    }

    /// A signed `coven.psyche.role-catalog.v2` packet for catalog v2 (#157).
    fn review_packet(case: &Case, enrollment: &Value, text: &str) -> Value {
        let lane = |role: &str| {
            let worker = enrollment["workers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["role"] == role)
                .unwrap();
            json!({"id": worker["id"], "executableDigest": worker["executableDigest"]})
        };
        let descriptor = json!({
            "profile": REVIEW_PROFILE, "runtime": "psyche", "operation": "propose-then-review",
            "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
            "workers": [
                {"role": "implementer", "enrollment": lane("implementer"),
                 "capabilities": ["analysis.read"],
                 "scopes": [{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                             "access": "read", "recursive": false}]},
                {"role": "reviewer", "enrollment": lane("reviewer"),
                 "capabilities": [], "scopes": []}
            ]
        });
        let mut packet = case.receipt["packet"].clone();
        packet["request"] = json!({"profile": REVIEW_PROFILE, "operation": "propose-then-review",
            "text": text, "catalogDigest": CATALOG_V2});
        packet["invocation"]["profile"] = json!(REVIEW_PROFILE);
        packet["invocation"]["workerEnrollment"] = enrollment.clone();
        let runtime = &mut packet["executionBinding"]["runtime"];
        runtime["descriptorVersion"] = json!("role-catalog.2");
        runtime["descriptorDigest"]["value"] = json!(digest_of(&descriptor));
        packet_sign(&mut packet);
        packet
    }

    #[test]
    fn an_unenrolled_host_refuses_a_working_role_packet_before_any_storage() {
        let c = Case::new();
        let executable = |n: char| format!("sha256:{}", n.to_string().repeat(64));
        let enrollment = review_enrollment(&executable('a'), &executable('b'));
        let packet = review_packet(&c, &enrollment, "public proposal");
        let p = c.file("packet.json", &packet);
        // The packet verifies, so this is the host's refusal and not a decode failure.
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        assert_eq!(c.call("lookup", Some(&p))["status"], "not_found");
        assert_eq!(
            pair_count(&c, Some(REVIEW_PROFILE))["status"],
            "trust_unavailable"
        );
        // A self-review is refused as a grant denial before the host is consulted.
        let mut own = review_enrollment(&executable('a'), &executable('a'));
        own["workers"][1]["id"] = json!("test:implementer");
        let p = c.file("self.json", &review_packet(&c, &own, "public proposal"));
        assert_eq!(c.call("adopt", Some(&p))["status"], "grant_denied");
        assert!(!c.dir.path().join("data").exists());
    }

    #[cfg(target_os = "macos")]
    const REVIEW_KEY: &str = "psyche.automation.role-catalog.v2";
    /// Pin of the admitted pair for enrollments `test:implementer` and `test:reviewer`.
    /// Executable digests are not part of an admitted set, so it holds for any worker build.
    #[cfg(target_os = "macos")]
    const REVIEW_ADMITTED: &str =
        "sha256:d3eec52fbd9aeb64052d7bd92083c5ded224a9f2addce9ad761de808a4d12e3b";
    #[cfg(target_os = "macos")]
    const LANE_DB: &str = "automation-lane-host.sqlite3";

    #[cfg(target_os = "macos")]
    fn review_workers() -> (&'static Path, &'static Path) {
        (
            Path::new(assert_cmd::cargo::cargo_bin!("psyche-implementer-worker")),
            Path::new(assert_cmd::cargo::cargo_bin!("psyche-reviewer-worker")),
        )
    }

    /// The diagnostic reviewer. Built as an example, like the diagnostic two-lane worker.
    #[cfg(target_os = "macos")]
    fn fault_reviewer() -> PathBuf {
        let path = fault_worker().with_file_name("psyche-fault-reviewer");
        assert!(
            path.is_file(),
            "build the diagnostic reviewer first: cargo build --locked -p psyche-cli --example psyche-fault-reviewer"
        );
        path
    }

    /// Enrolls the installed implementer and the given reviewer under the working-roles key
    /// only, and signs a packet for that enrollment.
    #[cfg(target_os = "macos")]
    fn configured_review(c: &Case, reviewer: &Path, text: &str) -> (Value, Value, Value) {
        let (implementer, _) = review_workers();
        let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
        let enrollment = review_enrollment(&of(implementer), &of(reviewer));
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"][REVIEW_KEY] = json!({"enrollment": enrollment,
            "implementerExecutable": implementer, "reviewerExecutable": reviewer});
        let packet = review_packet(c, &enrollment, text);
        (conf, enrollment, packet)
    }

    /// Every lane claim, read independently of the runtime: role, worker, and whether its
    /// entry and its result are retained.
    #[cfg(target_os = "macos")]
    fn lane_rows(data: &Path) -> Vec<(String, String, bool, bool)> {
        let db = rusqlite::Connection::open_with_flags(
            data.join(LANE_DB),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut rows = db
            .prepare(
                "SELECT c.role, c.worker,
                        EXISTS(SELECT 1 FROM entries e WHERE e.execution=c.execution AND e.role=c.role),
                        EXISTS(SELECT 1 FROM results r WHERE r.execution=c.execution AND r.role=c.role)
                 FROM claims c ORDER BY c.role",
            )
            .unwrap();
        rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[cfg(target_os = "macos")]
    fn rejected_outcome() -> Value {
        json!({
            "disposition": "failed",
            "partialFailures": [
                {"step": "reviewer", "reason": "review_rejected", "recovered": false}
            ],
            "recoveryDisposition": "not_required"
        })
    }

    /// #157. An implementer result settles only with a reviewer approval from a different
    /// enrollment, and recovery reopens the original assignment.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_implementer_result_settles_only_with_the_reviewers_approval() {
        let mut c = Case::new();
        let (_, reviewer) = review_workers();
        let text = "public proposal";
        let (conf, enrollment, packet) = configured_review(&c, reviewer, text);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("review.json", &packet);
        let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
        let advertised = pair_count(&c, Some(REVIEW_PROFILE));
        assert_eq!(advertised["status"], "observed", "{advertised}");
        assert_eq!(advertised["profile"], REVIEW_PROFILE);
        assert_eq!(advertised["workerEnrollment"], enrollment);
        assert_eq!(advertised["supportedCatalogs"], json!([CATALOG_V2]));
        assert_eq!(advertised["counts"], json!([0, 0]));
        // The working-roles key enrolls no other profile.
        assert_eq!(pair_count(&c, None)["status"], "trust_unavailable");
        assert_eq!(
            pair_count(&c, Some(ROLE_PROFILE))["status"],
            "trust_unavailable"
        );

        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        let proposal = text_digest(text);
        let lanes = result["workers"].as_array().unwrap();
        assert_eq!(
            result["profile"],
            "psyche.automation.role-catalog-result.v2"
        );
        assert_eq!(result["outcome"], "succeeded");
        assert_eq!(result["outputDigest"], proposal);
        assert_eq!(result["catalogDigest"], CATALOG_V2);
        assert_eq!(result["admittedDigest"], REVIEW_ADMITTED);
        assert!(result.get("failedDependency").is_none());
        assert_eq!(
            lanes[0],
            json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "succeeded",
                   "role": "implementer", "assignmentDigest": lanes[0]["assignmentDigest"],
                   "outputDigest": proposal, "entryDigest": lanes[0]["entryDigest"]})
        );
        assert_eq!(
            lanes[1],
            json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "succeeded",
                   "role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"],
                   "outputDigest": proposal, "predecessorDigest": proposal,
                   "entryDigest": lanes[1]["entryDigest"]})
        );
        assert_ne!(lanes[0]["assignmentDigest"], lanes[1]["assignmentDigest"]);
        assert_ne!(lanes[0]["entryDigest"], lanes[1]["entryDigest"]);

        // Each lane was admitted on its own, and the reviewer's admission names the
        // retained proposal frame it depends on.
        let asked = c.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0]["role"], "implementer");
        assert_eq!(asked[0]["assignmentDigest"], lanes[0]["assignmentDigest"]);
        assert_eq!(asked[0]["dependency"], Value::Null);
        assert_eq!(asked[1]["role"], "reviewer");
        assert_eq!(asked[1]["assignmentDigest"], lanes[1]["assignmentDigest"]);
        assert_eq!(
            asked[1]["dependency"],
            json!(format!("sha256:{}", digest_of(&lanes[0])))
        );

        // The two lanes are different enrollments, held in the lane ledger and nowhere else.
        let data = c.dir.path().join("data");
        let execution = first["executionId"].as_str().unwrap().to_owned();
        let bound = vec![(execution, CATALOG_V2.to_owned(), REVIEW_ADMITTED.to_owned())];
        assert_eq!(role_bindings(&data), bound);
        assert_eq!(
            lane_rows(&data),
            [
                (
                    "implementer".to_owned(),
                    "test:implementer".to_owned(),
                    true,
                    true
                ),
                (
                    "reviewer".to_owned(),
                    "test:reviewer".to_owned(),
                    true,
                    true
                )
            ]
        );
        assert!(!data.join("automation-pair-host.sqlite3").exists());
        assert_eq!(counts(&c), json!([1, 1]));

        // Readmission and lookup reopen the original assignment. No lane reruns or is asked for.
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert!(c.asked.lock().unwrap().is_empty());
        assert_eq!(c.call("lookup", Some(&p)), first);
        assert_eq!(counts(&c), json!([1, 1]));
        assert_eq!(
            c.events(&p, &json!({}))["status"],
            "unsupported_event_profile"
        );

        // A rejection receipt cannot settle an approval, and neither can a changed aggregate.
        let refused = c.file(
            "rejected.json",
            &c.settle_with(result, Some(&rejected_outcome())),
        );
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );
        let mut alone = result.clone();
        alone["workers"].as_array_mut().unwrap().pop();
        let mut doubled = result.clone();
        doubled["workers"][1] = doubled["workers"][0].clone();
        for (name, changed) in [("alone", alone), ("doubled", doubled)] {
            let refused = c.file(name, &c.settle(&changed));
            assert_eq!(
                c.call("verify", Some(&refused))["status"],
                "correlation_conflict",
                "{name}"
            );
        }
        assert_eq!(c.call("lookup", Some(&p)), first);

        let receipt = c.file("receipt.json", &c.settle(result));
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        assert_eq!(verified["result"], *result);

        // Restart with fresh admission disabled reopens the same result and receipt.
        let mut restarted = conf.clone();
        restarted["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
        fs::write(&c.config, toml::to_string(&restarted).unwrap()).unwrap();
        let reopened = c.call("lookup", Some(&p));
        assert_eq!(reopened["status"], "verified");
        assert_eq!(reopened["result"], *result);
        assert_eq!(c.call("adopt", Some(&p)), reopened);
        assert_eq!(role_bindings(&data), bound);
        assert_eq!(counts(&c), json!([1, 1]));

        // Rollback: without the enrollment the original execution still reopens, and
        // nothing fresh is admitted.
        let mut removed = conf.clone();
        removed["extensions"]
            .as_object_mut()
            .unwrap()
            .remove(REVIEW_KEY);
        fs::write(&c.config, toml::to_string(&removed).unwrap()).unwrap();
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
        // A host without the key has its own store and admits nothing fresh.
        let other = Case::new();
        let fresh = other.file("fresh.json", &review_packet(&other, &enrollment, text));
        assert_eq!(
            other.call("adopt", Some(&fresh))["status"],
            "trust_unavailable"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_rejected_proposal_fails_the_aggregate_and_settles_only_as_review_rejected() {
        let mut c = Case::new();
        let (_, reviewer) = review_workers();
        let (conf, _, packet) = configured_review(&c, reviewer, "");
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("review.json", &packet);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        let proposal = text_digest("");
        let lanes = result["workers"].as_array().unwrap();
        assert_eq!(result["outcome"], "failed");
        assert_eq!(result["outputDigest"], proposal);
        // The implementer's proposal is retained beside the rejection.
        assert_eq!(lanes[0]["outcome"], "succeeded");
        assert_eq!(lanes[0]["outputDigest"], proposal);
        assert_eq!(
            lanes[1],
            json!({"profile": "psyche.automation.review-outcome.v1", "outcome": "failed",
                   "role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"],
                   "predecessorDigest": proposal, "entryDigest": lanes[1]["entryDigest"],
                   "failure": {"code": "review_rejected", "proposalDigest": proposal}})
        );
        assert_eq!(
            result["failedDependency"],
            json!({"role": "reviewer", "assignmentDigest": lanes[1]["assignmentDigest"]})
        );
        let data = c.dir.path().join("data");
        assert_eq!(
            lane_rows(&data),
            [
                (
                    "implementer".to_owned(),
                    "test:implementer".to_owned(),
                    true,
                    true
                ),
                (
                    "reviewer".to_owned(),
                    "test:reviewer".to_owned(),
                    true,
                    true
                )
            ]
        );
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert_eq!(c.call("lookup", Some(&p)), first);

        // Only the exact rejection outcome settles it.
        let mut classed = rejected_outcome();
        classed["failureClass"] = json!("runtime_error");
        let mut other_step = rejected_outcome();
        other_step["partialFailures"][0]["step"] = json!("implementer");
        let mut other_reason = rejected_outcome();
        other_reason["partialFailures"][0]["reason"] = json!("expectation_mismatch");
        let mut recovered = rejected_outcome();
        recovered["partialFailures"][0]["recovered"] = json!(true);
        for (name, outcome) in [
            ("succeeded", json!({"disposition": "succeeded"})),
            ("bare", json!({"disposition": "failed"})),
            ("class", classed),
            ("step", other_step),
            ("reason", other_reason),
            ("recovered", recovered),
        ] {
            let refused = c.file(name, &c.settle_with(result, Some(&outcome)));
            assert_eq!(
                c.call("verify", Some(&refused))["status"],
                "correlation_conflict",
                "{name}"
            );
        }
        // A promoted aggregate is not this packet's result.
        let mut promoted = result.clone();
        promoted["outcome"] = json!("succeeded");
        promoted.as_object_mut().unwrap().remove("failedDependency");
        let refused = c.file("promoted.json", &c.settle(&promoted));
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );
        assert_eq!(c.call("lookup", Some(&p)), first);

        let receipt = c.file(
            "rejected.json",
            &c.settle_with(result, Some(&rejected_outcome())),
        );
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        assert_eq!(&verified["result"], result);
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    }

    /// A reviewer's claim alone never approves or rejects. Whatever it reports that the
    /// signed input does not imply leaves the proposal unsettled, on the original assignment.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_forged_or_missing_review_never_settles_an_implementer_result() {
        let fault = fault_reviewer();
        for mode in [
            // The diagnostic reviewer approves the empty proposal.
            "",
            "forged-rejection",
            "other-proposal",
            "crossed",
            "self-approval",
            "exit-nonzero",
            "silent",
        ] {
            let mut c = Case::new();
            let text = if mode.is_empty() {
                String::new()
            } else {
                format!("diagnostic fault:{mode}")
            };
            let (conf, _, packet) = configured_review(&c, &fault, &text);
            fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
            c.receipt["packet"] = packet.clone();
            let p = c.file("review.json", &packet);
            let first = c.call("adopt", Some(&p));
            assert_eq!(first["status"], "indeterminate", "{mode}: {first}");
            assert_eq!(first.as_object().unwrap().len(), 2, "{mode}");
            let data = c.dir.path().join("data");
            // The proposal is retained. The reviewer entered once and retained nothing.
            let rows = [
                (
                    "implementer".to_owned(),
                    "test:implementer".to_owned(),
                    true,
                    true,
                ),
                (
                    "reviewer".to_owned(),
                    "test:reviewer".to_owned(),
                    true,
                    false,
                ),
            ];
            assert_eq!(lane_rows(&data), rows, "{mode}");
            let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
            assert_eq!(counts(&c), json!([1, 1]), "{mode}");

            // No receipt settles the retained proposal on its own.
            let proposal = text_digest(&text);
            let i = &packet["invocation"];
            let alone = json!({"profile": "psyche.automation.role-catalog-result.v2",
                "producerInstance": i["producerInstance"], "invocationKey": i["invocationKey"],
                "attemptId": i["attemptId"], "requestDigest": i["requestDigest"],
                "executionId": first["executionId"], "outputDigest": proposal,
                "outcome": "succeeded"});
            let receipt = c.file("alone.json", &c.settle(&alone));
            assert_ne!(
                c.call("verify", Some(&receipt))["status"],
                "verified",
                "{mode}"
            );

            // Replay and lookup reopen the same unresolved assignment. The reviewer is
            // never asked for or entered again, with fresh admission on or off.
            for allow_fresh in [true, false] {
                let mut config = conf.clone();
                config["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(allow_fresh);
                fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
                assert_eq!(c.call("adopt", Some(&p)), first, "{mode}");
                assert!(c.asked.lock().unwrap().is_empty(), "{mode}");
                assert_eq!(c.call("lookup", Some(&p)), first, "{mode}");
                assert_eq!(counts(&c), json!([1, 1]), "{mode}");
                assert_eq!(lane_rows(&data), rows, "{mode}");
            }
        }
    }

    /// A lane the producer does not admit is never claimed or entered, and a withheld
    /// review leaves the proposal unsettled.
    #[cfg(target_os = "macos")]
    #[test]
    fn each_working_lane_needs_its_own_admission() {
        let (_, reviewer) = review_workers();
        for (answers, expected) in [
            ([Lane::Withhold, Lane::Admit], [0, 0]),
            ([Lane::Admit, Lane::Withhold], [1, 0]),
            ([Lane::Admit, Lane::ReplayFirst], [1, 0]),
            ([Lane::Admit, Lane::OtherRole], [1, 0]),
            ([Lane::Admit, Lane::OtherDependency], [1, 0]),
        ] {
            let name = format!("{answers:?}");
            let mut c = Case::new();
            let (conf, _, packet) = configured_review(&c, reviewer, "public proposal");
            fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
            c.receipt["packet"] = packet.clone();
            let p = c.file("review.json", &packet);
            c.lanes.set(answers);
            let first = c.call("adopt", Some(&p));
            assert_eq!(first["status"], "indeterminate", "{name}: {first}");
            let counts = |c: &Case| pair_count(c, Some(REVIEW_PROFILE))["counts"].clone();
            assert_eq!(counts(&c), json!(expected), "{name}");
            let data = c.dir.path().join("data");
            if expected == [0, 0] {
                assert!(!data.join(LANE_DB).exists(), "{name}");
            } else {
                assert_eq!(
                    lane_rows(&data),
                    [(
                        "implementer".to_owned(),
                        "test:implementer".to_owned(),
                        true,
                        true
                    )],
                    "{name}"
                );
            }
            // A producer that would now admit is never asked again.
            c.lanes.set([Lane::Admit; 2]);
            assert_eq!(c.call("adopt", Some(&p)), first, "{name}");
            assert!(c.asked.lock().unwrap().is_empty(), "{name}");
            assert_eq!(counts(&c), json!(expected), "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_self_review_an_unknown_role_and_a_widened_grant_enter_no_lane() {
        let c = Case::new();
        let (implementer, reviewer) = review_workers();
        let (conf, enrollment, packet) = configured_review(&c, reviewer, "public proposal");
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let data = c.dir.path().join("data");
        let refused = |name: &str, packet: &Value, status: &str| {
            let p = c.file(name, packet);
            assert_eq!(c.call("adopt", Some(&p))["status"], status, "{name}");
            assert_eq!(c.call("lookup", Some(&p))["status"], status, "{name}");
            assert!(!data.join(LANE_DB).exists(), "{name}");
            assert!(
                !data.join("automation-role-host.sqlite3").exists(),
                "{name}"
            );
            assert!(!data.join("automation.sqlite3").exists(), "{name}");
        };
        // Self-review: the implementer's enrollment signed into both roles.
        let mut own = enrollment.clone();
        own["workers"][1]["id"] = own["workers"][0]["id"].clone();
        own["workers"][1]["executableDigest"] = own["workers"][0]["executableDigest"].clone();
        refused(
            "self",
            &review_packet(&c, &own, "public proposal"),
            "grant_denied",
        );
        // Unknown roles, catalog v1's included.
        for role in ["approver", "verifier"] {
            let mut unknown = enrollment.clone();
            unknown["workers"][1]["role"] = json!(role);
            let mut signed = packet.clone();
            signed["invocation"]["workerEnrollment"] = unknown;
            packet_sign(&mut signed);
            refused(role, &signed, "grant_denied");
        }
        // A widened grant: the binding commits a descriptor that lets the reviewer read.
        let mut wide = packet.clone();
        let lane = |index: usize| {
            let worker = &enrollment["workers"][index];
            json!({"id": worker["id"], "executableDigest": worker["executableDigest"]})
        };
        let read = json!([{"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
            "access": "read", "recursive": false}]);
        let descriptor = json!({
            "profile": REVIEW_PROFILE, "runtime": "psyche", "operation": "propose-then-review",
            "maxTextBytes": 4096, "catalogDigest": CATALOG_V2,
            "workers": [
                {"role": "implementer", "enrollment": lane(0),
                 "capabilities": ["analysis.read"], "scopes": read},
                {"role": "reviewer", "enrollment": lane(1),
                 "capabilities": ["analysis.read"], "scopes": read}
            ]
        });
        wide["executionBinding"]["runtime"]["descriptorDigest"]["value"] =
            json!(digest_of(&descriptor));
        packet_sign(&mut wide);
        refused("wide-descriptor", &wide, "grant_denied");
        let mut granted = packet.clone();
        let more = json!(["analysis.read", "artifact.write"]);
        granted["executionBinding"]["capabilities"]["requested"] = more.clone();
        granted["executionBinding"]["capabilities"]["granted"] = more;
        packet_sign(&mut granted);
        refused("wide-binding", &granted, "grant_denied");
        // Catalog v1 under this profile.
        let mut other = packet.clone();
        other["request"]["catalogDigest"] = json!(CATALOG_V1);
        other["invocation"]["workerEnrollment"]["catalogDigest"] = json!(CATALOG_V1);
        packet_sign(&mut other);
        refused("catalog-v1", &other, "grant_denied");

        // An enrollment the owner did not configure is refused before any lane.
        let p = c.file("signed.json", &packet);
        let unconfigured = |mutate: &dyn Fn(&mut Value)| {
            let mut changed = conf.clone();
            mutate(&mut changed["extensions"][REVIEW_KEY]);
            fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
            assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
            assert!(!data.join(LANE_DB).exists());
            assert!(!data.join("automation-role-host.sqlite3").exists());
        };
        unconfigured(&|k| k["enrollment"]["workers"][1]["id"] = json!("test:other-reviewer"));
        unconfigured(&|k| {
            k["enrollment"]["workers"][0]["familiarRestriction"] = json!("restricted")
        });
        unconfigured(&|k| k["reviewerExecutable"] = k["implementerExecutable"].clone());
        // An owner enrollment outside catalog v2's two lanes is no enrollment at all. One
        // executable in both lanes is a self-review the owner cannot configure.
        let implementer_pin = format!("sha256:{}", digest(&fs::read(implementer).unwrap()));
        let broken: [&dyn Fn(&mut Value); 9] = [
            // A widened grant: no worker carries its own grant, and no enrollment adds one.
            &|e| e["workers"][1]["capabilities"] = json!(["analysis.read"]),
            &|e| e["workers"][0]["grant"] = json!({"capabilities": ["artifact.write"]}),
            &|e| e["grant"] = json!(["analysis.read"]),
            &|e| e["catalogDigest"] = json!(CATALOG_V1),
            &|e| {
                e["workers"].as_array_mut().unwrap().pop();
            },
            &|e| e["workers"][1]["role"] = json!("implementer"),
            &|e| e["workers"][1]["id"] = json!("test:implementer"),
            &|e| e["workers"][1]["executableDigest"] = json!(implementer_pin),
            &|e| {
                let mut third = e["workers"][1].clone();
                third["id"] = json!("test:second-reviewer");
                e["workers"].as_array_mut().unwrap().push(third);
            },
        ];
        for mutate in broken {
            let mut changed = conf.clone();
            mutate(&mut changed["extensions"][REVIEW_KEY]["enrollment"]);
            fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
            assert_eq!(
                pair_count(&c, Some(REVIEW_PROFILE))["status"],
                "trust_unavailable"
            );
            assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
            assert!(!data.join(LANE_DB).exists());
        }
        // Neither role-catalog key admits the other profile's packet.
        let mut v1 = conf.clone();
        let (v1_conf, _, v1_packet) = configured_role_catalog(&c);
        v1["extensions"][ROLE_KEY] = v1_conf["extensions"][ROLE_KEY].clone();
        v1["extensions"].as_object_mut().unwrap().remove(REVIEW_KEY);
        fs::write(&c.config, toml::to_string(&v1).unwrap()).unwrap();
        assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let v1_file = c.file("v1.json", &v1_packet);
        assert_eq!(
            c.call("adopt", Some(&v1_file))["status"],
            "trust_unavailable"
        );
        assert!(!data.join(LANE_DB).exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn working_role_recovery_reads_only_the_original_binding_and_lanes() {
        let mut c = Case::new();
        let (_, reviewer) = review_workers();
        let (mut conf, _, packet) = configured_review(&c, reviewer, "public proposal");
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("review.json", &packet);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available", "{first}");
        let terminal = c.file("receipt.json", &c.settle(&first["result"]));
        let home = c.dir.path().join("data");
        let role_db = "automation-role-host.sqlite3";

        // Lane evidence without its binding is not a result, and recovery never recreates it.
        let restored = c.dir.path().join("restore");
        psyche_store::prepare_data_dir(&restored).unwrap();
        for name in ["automation.sqlite3", LANE_DB] {
            database_snapshot(&home.join(name), &restored.join(name));
        }
        conf["data_dir"] = json!(restored);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        for cmd in ["adopt", "lookup"] {
            assert_eq!(
                c.call(cmd, Some(&p))["status"],
                "storage_unavailable",
                "{cmd}"
            );
        }
        assert_eq!(
            c.call("verify", Some(&terminal))["status"],
            "storage_unavailable"
        );
        assert!(!restored.join(role_db).exists());

        // Another admitted set bound to the original execution is a conflict, never a rebind.
        database_snapshot(&home.join(role_db), &restored.join(role_db));
        {
            let db = rusqlite::Connection::open(restored.join(role_db)).unwrap();
            let admitted: Vec<u8> = db
                .query_row("SELECT admitted FROM assignments", [], |r| r.get(0))
                .unwrap();
            let other = String::from_utf8(admitted)
                .unwrap()
                .replace("test:reviewer", "test:other-reviewer");
            db.execute(
                "UPDATE assignments SET admitted=?, digest=?",
                rusqlite::params![
                    other.as_bytes(),
                    format!("sha256:{}", digest(other.as_bytes()))
                ],
            )
            .unwrap();
        }
        for cmd in ["adopt", "lookup"] {
            assert_eq!(
                c.call(cmd, Some(&p))["status"],
                "correlation_conflict",
                "{cmd}"
            );
        }
        assert_eq!(
            c.call("verify", Some(&terminal))["status"],
            "correlation_conflict"
        );

        // The binding without its lane evidence is an unresolved execution, never a result.
        fs::remove_file(restored.join(role_db)).unwrap();
        database_snapshot(&home.join(role_db), &restored.join(role_db));
        let lanes = restored.join(LANE_DB);
        let held = c.dir.path().join("held-lanes.sqlite3");
        fs::rename(&lanes, &held).unwrap();
        let unresolved = c.call("adopt", Some(&p));
        assert_eq!(unresolved["status"], "indeterminate", "{unresolved}");
        assert_eq!(unresolved["executionId"], first["executionId"]);
        assert!(c.asked.lock().unwrap().is_empty());
        assert!(!lanes.exists());

        // The original binding and lanes restore the original result and receipt.
        fs::rename(&held, &lanes).unwrap();
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    }

    /// Catalog v1's digest and verifier lanes, enrolled under the role-catalog key only.
    #[cfg(target_os = "macos")]
    fn configured_role_catalog(c: &Case) -> (Value, Value, Value) {
        let digest_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-digest-worker"));
        let verifier_path = Path::new(assert_cmd::cargo::cargo_bin!("psyche-verifier-worker"));
        let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
        let enrollment = role_enrollment(&of(digest_path), &of(verifier_path));
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"][ROLE_KEY] = json!({"enrollment": enrollment,
            "digestExecutable": digest_path, "verifierExecutable": verifier_path});
        let packet = role_catalog_packet(c, &enrollment);
        (conf, enrollment, packet)
    }

    /// Every committed role binding: execution, catalog pin and admitted-set pin.
    #[cfg(target_os = "macos")]
    fn role_bindings(data: &Path) -> Vec<(String, String, String)> {
        let db = rusqlite::Connection::open(data.join("automation-role-host.sqlite3")).unwrap();
        let mut rows = db
            .prepare("SELECT execution,catalog,digest FROM assignments ORDER BY execution")
            .unwrap();
        rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_enrolled_role_catalog_binds_its_admitted_set_and_runs_both_lanes() {
        let mut c = Case::new();
        let (conf, enrollment, packet) = configured_role_catalog(&c);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("role.json", &packet);
        let advertised = pair_count(&c, Some(ROLE_PROFILE));
        assert_eq!(advertised["status"], "observed", "{advertised}");
        assert_eq!(advertised["profile"], ROLE_PROFILE);
        assert_eq!(advertised["workerEnrollment"], enrollment);
        assert_eq!(advertised["supportedCatalogs"], json!([CATALOG_V1]));
        assert_eq!(advertised["counts"], json!([0, 0]));
        // The role-catalog key enrolls neither two-lane profile.
        assert_eq!(pair_count(&c, None)["status"], "trust_unavailable");

        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        assert_eq!(
            result["profile"],
            "psyche.automation.role-catalog-result.v1"
        );
        assert_eq!(result["catalogDigest"], CATALOG_V1);
        assert_eq!(result["admittedDigest"], ADMITTED);
        assert_eq!(result["workers"][0]["role"], "digest");
        assert_eq!(result["workers"][1]["role"], "verifier");
        let data = c.dir.path().join("data");
        let execution = first["executionId"].as_str().unwrap().to_owned();
        let bound = vec![(execution, CATALOG_V1.to_owned(), ADMITTED.to_owned())];
        assert_eq!(role_bindings(&data), bound);
        assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));

        // Readmission and lookup reopen the original execution and binding. No lane reruns.
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert_eq!(c.call("lookup", Some(&p)), first);
        assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));
        assert_eq!(
            c.events(&p, &json!({}))["status"],
            "unsupported_event_profile"
        );
        let receipt = c.file("receipt.json", &c.settle(result));
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        assert_eq!(verified["result"], *result);
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
        assert_eq!(role_bindings(&data), bound);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn role_catalog_recovery_reads_only_the_original_binding() {
        let mut c = Case::new();
        let (mut conf, _, packet) = configured_role_catalog(&c);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let p = c.file("role.json", &packet);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available", "{first}");
        let terminal = c.file("receipt.json", &c.settle(&first["result"]));
        let home = c.dir.path().join("data");
        let role_db = "automation-role-host.sqlite3";

        // Worker evidence without its binding is not a result, and recovery never recreates it.
        let restored = c.dir.path().join("restore");
        psyche_store::prepare_data_dir(&restored).unwrap();
        for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
            database_snapshot(&home.join(name), &restored.join(name));
        }
        conf["data_dir"] = json!(restored);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        for cmd in ["adopt", "lookup"] {
            assert_eq!(
                c.call(cmd, Some(&p))["status"],
                "storage_unavailable",
                "{cmd}"
            );
        }
        assert_eq!(
            c.call("verify", Some(&terminal))["status"],
            "storage_unavailable"
        );
        assert!(!restored.join(role_db).exists());

        // Another admitted set bound to the original execution is a conflict, never a rebind.
        database_snapshot(&home.join(role_db), &restored.join(role_db));
        {
            let db = rusqlite::Connection::open(restored.join(role_db)).unwrap();
            let admitted: Vec<u8> = db
                .query_row("SELECT admitted FROM assignments", [], |r| r.get(0))
                .unwrap();
            let other = String::from_utf8(admitted)
                .unwrap()
                .replace("test:verifier", "test:other-verifier");
            db.execute(
                "UPDATE assignments SET admitted=?, digest=?",
                rusqlite::params![
                    other.as_bytes(),
                    format!("sha256:{}", digest(other.as_bytes()))
                ],
            )
            .unwrap();
        }
        for cmd in ["adopt", "lookup"] {
            assert_eq!(
                c.call(cmd, Some(&p))["status"],
                "correlation_conflict",
                "{cmd}"
            );
        }
        assert_eq!(
            c.call("verify", Some(&terminal))["status"],
            "correlation_conflict"
        );

        // The original binding restores the original result and receipt.
        fs::remove_file(restored.join(role_db)).unwrap();
        database_snapshot(&home.join(role_db), &restored.join(role_db));
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_incomplete_role_catalog_lane_keeps_its_binding_and_never_reenters() {
        let (digest_path, _) = installed_workers();
        let fault = fault_worker();
        let mut c = Case::new();
        let of = |path: &Path| format!("sha256:{}", digest(&fs::read(path).unwrap()));
        let enrollment = role_enrollment(&of(digest_path), &of(&fault));
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"][ROLE_KEY] = json!({"enrollment": enrollment,
            "digestExecutable": digest_path, "verifierExecutable": fault});
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let mut packet = role_catalog_packet(&c, &enrollment);
        packet["request"]["text"] = json!("diagnostic fault:exit-nonzero");
        packet_sign(&mut packet);
        c.receipt["packet"] = packet.clone();
        let file = c.file("packet.json", &packet);
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{first}");
        let data = c.dir.path().join("data");
        let execution = first["executionId"].as_str().unwrap().to_owned();
        let bound = vec![(execution, CATALOG_V1.to_owned(), ADMITTED.to_owned())];
        assert_eq!(role_bindings(&data), bound);
        assert_eq!(retained_roles(&data), ["digest"]);
        // Replay and lookup reopen the same unresolved attempt under its original binding.
        assert_eq!(c.call("adopt", Some(&file)), first);
        assert_eq!(c.call("lookup", Some(&file)), first);
        assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!([1, 1]));
        assert_eq!(retained_roles(&data), ["digest"]);
        assert_eq!(role_bindings(&data), bound);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_role_catalog_enrollment_the_owner_did_not_configure_is_refused() {
        let c = Case::new();
        let (conf, enrollment, packet) = configured_role_catalog(&c);
        let p = c.file("role.json", &packet);
        let data = c.dir.path().join("data");
        let refused = |mutate: &dyn Fn(&mut Value)| {
            let mut changed = conf.clone();
            mutate(&mut changed["extensions"][ROLE_KEY]);
            fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
            assert_eq!(c.call("adopt", Some(&p))["status"], "trust_unavailable");
            assert!(!data.join("automation-role-host.sqlite3").exists());
            assert!(!data.join("automation-pair-host.sqlite3").exists());
        };
        // Another enrollment, restriction or executable than the signed one.
        refused(&|k| k["enrollment"]["workers"][1]["id"] = json!("test:other-verifier"));
        refused(&|k| k["enrollment"]["workers"][0]["familiarRestriction"] = json!("restricted"));
        refused(&|k| {
            k["verifierExecutable"] = k["digestExecutable"].clone();
        });
        // An owner enrollment outside catalog v1's two lanes is no enrollment at all.
        let broken: [&dyn Fn(&mut Value); 4] = [
            &|e| e["catalogDigest"] = json!(format!("sha256:{}", "c".repeat(64))),
            &|e| {
                e["workers"].as_array_mut().unwrap().pop();
            },
            &|e| e["workers"][1]["role"] = json!("digest"),
            &|e| {
                let mut third = e["workers"][1].clone();
                third["id"] = json!("test:reader");
                third["role"] = json!("reader");
                e["workers"].as_array_mut().unwrap().push(third);
            },
        ];
        for mutate in broken {
            let mut changed = conf.clone();
            mutate(&mut changed["extensions"][ROLE_KEY]["enrollment"]);
            fs::write(&c.config, toml::to_string(&changed).unwrap()).unwrap();
            assert_eq!(
                pair_count(&c, Some(ROLE_PROFILE))["status"],
                "trust_unavailable"
            );
        }
        // A two-lane packet for the same workers is not admitted by the role-catalog key.
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let (_, pair) = configured_pair(&c);
        let pair = c.file("pair.json", &pair);
        assert_eq!(c.call("adopt", Some(&pair))["status"], "trust_unavailable");
        assert_eq!(enrollment["catalogDigest"], CATALOG_V1);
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
    #[test]
    fn signed_no_effect_closure_is_exclusive_and_bound_to_the_parent_receipt() {
        for mode in ["withdrawn", "expired", "issued", "race"] {
            let mut c = Case::new();
            let (mut config, packet) = configured_pair(&c);
            config["extensions"]["psyche.automation.protected-close.v1"] = json!({"enabled":true});
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            c.receipt["packet"] = packet.clone();
            let packet_file = c.file("pair.json", &packet);
            let pair = c.call("adopt", Some(&packet_file));
            assert_eq!(pair["status"], "result_available");
            let i = &packet["invocation"];
            let now = OffsetDateTime::now_utc();
            let lifetime = if mode == "expired" { 2 } else { 90 };
            let deadline = now + time::Duration::seconds(lifetime);
            let mut pending = json!({"profile":"coven.psyche.protected-step.v2","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":pair["executionId"],"laneId":pair["result"]["workers"][1]["assignmentDigest"],"stepId":"test:close","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(deadline),"authentication":i["authentication"],"integrity":i["integrity"]});
            let v2 = "opencoven:coven-psyche-protected-step:v2";
            seal(&mut pending, v2);
            let request = c.file("pending.json", &pending);
            assert_eq!(
                c.call("protected-step", Some(&request))["status"],
                "pending"
            );
            let mut bind = pending.clone();
            for key in ["decisionRef", "phase", "issuedAt", "expiresAt"] {
                bind.as_object_mut().unwrap().remove(key);
            }
            bind["pendingDigest"] = json!(format!("sha256:{}", digest_of(&pending)));
            let mut reserve = bind.clone();
            reserve["profile"] = json!("coven.psyche.protected-issuance.v1");
            reserve["reservedAt"] = json!(timestamp(now));
            seal(&mut reserve, "opencoven:coven-psyche-protected-issuance:v1");
            let reservation = c.file("reserve.json", &reserve);
            let mut closure = bind;
            closure["profile"] = json!("coven.psyche.protected-close.v1");
            closure["outcome"] = json!(if mode == "expired" {
                "expired"
            } else {
                "withdrawn"
            });
            closure["closedAt"] = json!(timestamp(now));
            let domain = "opencoven:coven-psyche-protected-close:v1";
            seal(&mut closure, domain);
            if mode == "expired" {
                let early = c.file("too-early.json", &closure);
                assert_eq!(
                    c.call("protected-close", Some(&early))["status"],
                    "grant_expired"
                );
                if let Ok(wait) = (deadline - OffsetDateTime::now_utc()).try_into() {
                    thread::sleep(wait);
                }
                closure["closedAt"] = json!(timestamp(OffsetDateTime::now_utc()));
                seal(&mut closure, domain);
            }
            let close = c.file("close.json", &closure);
            let mut approved = pending.clone();
            approved["phase"] = json!("approved");
            approved["decisionRef"] = json!("owner:signed-once");
            seal(&mut approved, v2);
            let approval = c.file("approval.json", &approved);
            if mode != "expired" {
                assert_eq!(
                    c.call("protected-step", Some(&approval))["status"],
                    "correlation_conflict"
                );
            }
            if mode == "race" {
                let reserve_child = c.spawn("protected-reserve-approval", Some(&reservation));
                let close_child = c.spawn("protected-close", Some(&close));
                let reserved = report(reserve_child.wait_with_output().unwrap());
                let closed = report(close_child.wait_with_output().unwrap());
                assert!(matches!(
                    (reserved["status"].as_str(), closed["status"].as_str()),
                    (Some("reserved"), Some("correlation_conflict"))
                        | (Some("correlation_conflict"), Some("closed"))
                ));
                assert_eq!(c.call("protected-count", None)["count"], 0);
                continue;
            }
            if mode == "issued" {
                assert_eq!(
                    c.call("protected-reserve-approval", Some(&reservation))["status"],
                    "reserved"
                );
                assert_eq!(
                    c.call("protected-lookup", Some(&request))["status"],
                    "reserved"
                );
                assert_eq!(
                    c.call("protected-close", Some(&close))["status"],
                    "correlation_conflict"
                );
                let premature = c.file("ordinary.json", &c.settle(&pair["result"]));
                assert_eq!(
                    c.call("verify", Some(&premature))["status"],
                    "correlation_conflict"
                );
                assert_eq!(
                    c.call("protected-step", Some(&approval))["status"],
                    "applied"
                );
                assert_eq!(
                    c.call("protected-step", Some(&approval))["status"],
                    "approval_already_consumed"
                );
                assert_eq!(c.call("protected-count", None)["count"], 1);
                continue;
            }
            config["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            let home = c.dir.path().join("data");
            let stale = c.dir.path().join("pre-closure.sqlite3");
            database_snapshot(&home.join("automation-protected-step.sqlite3"), &stale);
            let closed = c.call("protected-close", Some(&close));
            assert_eq!(closed["status"], "closed", "{closed}");
            assert_eq!(closed["outcome"], mode);
            assert_eq!(closed, c.call("protected-close", Some(&close)));
            assert_eq!(closed, c.call("protected-lookup", Some(&request)));
            let mut conflicting = closure.clone();
            conflicting["pendingDigest"] = json!(format!("sha256:{}", "00".repeat(32)));
            seal(&mut conflicting, domain);
            let other = c.file("conflicting.json", &conflicting);
            assert_eq!(
                c.call("protected-close", Some(&other))["status"],
                "correlation_conflict"
            );
            let closure_digest = format!("sha256:{}", digest_of(&closure));
            assert_eq!(closed["closureDigest"], closure_digest);
            let persisted = c.call("lookup", Some(&packet_file));
            assert_eq!(persisted["closureDigest"], closure_digest);
            assert_eq!(persisted["result"], pair["result"]);
            let mut receipt = c.settle(&pair["result"]);
            let bare = c.file("bare.json", &receipt);
            assert_eq!(
                c.call("verify", Some(&bare))["status"],
                "correlation_conflict"
            );
            let mut ext = json!({"profile":"coven.psyche.protected-close-receipt.v1","producerInstance":i["producerInstance"],
                "receiptId":receipt["baseReceipt"]["receiptId"],"receiptDigest":format!("sha256:{}",digest_of(&receipt)),
                "closureDigest":closure_digest,"authentication":i["authentication"],"integrity":i["integrity"]});
            seal(
                &mut ext,
                "opencoven:coven-psyche-protected-close-receipt:v1",
            );
            receipt["protectedClosure"] = ext;
            let terminal = c.file("terminal.json", &receipt);
            let verified = c.call("verify", Some(&terminal));
            assert_eq!(verified["status"], "verified", "{verified}");
            assert_eq!(verified["result"], pair["result"]);
            assert_eq!(
                c.call("verify", Some(&bare))["status"],
                "correlation_conflict"
            );
            assert_eq!(c.call("protected-close", Some(&close)), closed);
            assert_eq!(c.call("pair-host-count", None)["counts"], json!([1, 1]));
            assert_eq!(c.call("protected-count", None)["count"], 0);
            let restored = c.dir.path().join("restore");
            psyche_store::prepare_data_dir(&restored).unwrap();
            for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
                database_snapshot(&home.join(name), &restored.join(name));
            }
            config["data_dir"] = json!(restored);
            fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
            assert_eq!(
                c.call("verify", Some(&terminal))["status"],
                "storage_unavailable"
            );
            assert_eq!(
                c.call("protected-close", Some(&close))["status"],
                "storage_unavailable"
            );
            let adjunct = restored.join("automation-protected-step.sqlite3");
            fs::copy(&stale, &adjunct).unwrap();
            assert_eq!(
                c.call("lookup", Some(&packet_file))["status"],
                "storage_unavailable"
            );
            assert_eq!(
                c.call("protected-close", Some(&close))["status"],
                "storage_unavailable"
            );
            fs::remove_file(&adjunct).unwrap();
            database_snapshot(&home.join("automation-protected-step.sqlite3"), &adjunct);
            assert_eq!(c.call("verify", Some(&terminal))["status"], "verified");
            assert_eq!(c.call("protected-close", Some(&close)), closed);
            assert_eq!(c.call("pair-host-count", None)["counts"], json!([1, 1]));
            assert_eq!(c.call("protected-count", None)["count"], 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn protected_continuation_recovers_its_original_lane_and_consumes_once() {
        let mut c = Case::new();
        let (mut conf, packet) = configured_pair(&c);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        c.receipt["packet"] = packet.clone();
        let packet_file = c.file("original.json", &packet);
        let damaged_dir = c.dir.path().join("damaged");
        psyche_store::prepare_data_dir(&damaged_dir).unwrap();
        let damaged = damaged_dir.join("automation-protected-step.sqlite3");
        fs::write(&damaged, b"unavailable protected state").unwrap();
        let mut damaged_config = conf.clone();
        damaged_config["data_dir"] = json!(damaged_dir);
        fs::write(&c.config, toml::to_string(&damaged_config).unwrap()).unwrap();
        assert_eq!(
            c.call("adopt", Some(&packet_file))["status"],
            "storage_unavailable"
        );
        assert_eq!(c.call("pair-host-count", None)["counts"], json!([0, 0]));
        fs::remove_file(damaged).unwrap();
        assert_eq!(
            c.call("adopt", Some(&packet_file))["status"],
            "indeterminate"
        );
        assert_eq!(c.call("pair-host-count", None)["counts"], json!([0, 0]));
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let pair = c.call("adopt", Some(&packet_file));
        assert_eq!(pair["status"], "result_available", "{pair}");
        let parent_path = c.dir.path().join("data/automation.sqlite3");
        let parent_version = || {
            rusqlite::Connection::open(&parent_path)
                .unwrap()
                .pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))
                .unwrap()
        };
        assert_eq!(parent_version(), 1);
        let receipt = c.file("settle.json", &c.settle(&pair["result"]));
        let i = &packet["invocation"];
        let now = OffsetDateTime::now_utc();
        let mut pending = json!({"profile":"coven.psyche.protected-step.v1","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":pair["executionId"],"laneId":pair["result"]["workers"][1]["assignmentDigest"],"stepId":"test:marker","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(now+time::Duration::minutes(2)),"authentication":i["authentication"],"integrity":i["integrity"]});
        let domain = "opencoven:coven-psyche-protected-step:v1";
        seal(&mut pending, domain);
        let p = c.file("pending.json", &pending);
        assert_eq!(c.call("protected-step", Some(&p))["status"], "pending");
        assert_eq!(c.call("protected-count", None)["count"], 0);
        assert_eq!(
            c.call("verify", Some(&receipt))["status"],
            "correlation_conflict"
        );
        assert_eq!(parent_version(), 2);
        let protected_name = "automation-protected-step.sqlite3";
        let home = c.dir.path().join("data");
        let pending_snapshot = c.dir.path().join("pending-snapshot.sqlite3");
        database_snapshot(&home.join(protected_name), &pending_snapshot);
        let commitment = format!("sha256:{}", digest_of(&pending));
        assert_eq!(
            c.call("lookup", Some(&packet_file))["protectedStepDigest"],
            commitment
        );
        let mut approved = pending.clone();
        approved["phase"] = json!("approved");
        approved["decisionRef"] = json!("owner:allow-one");
        seal(&mut approved, domain);
        for (field, value) in [
            ("graphId", "other-graph"),
            ("laneId", "other-assignment"),
            ("attemptId", "other-attempt"),
            ("scopeDigest", &"11".repeat(32)),
            ("stepId", "other-step"),
            ("approvalRef", "other-request"),
        ] {
            let mut changed = approved.clone();
            changed[field] = json!(value);
            seal(&mut changed, domain);
            let file = c.file("changed.json", &changed);
            assert!(matches!(
                c.call("protected-step", Some(&file))["status"].as_str(),
                Some("correlation_conflict" | "not_found")
            ));
        }
        let approval = c.file("approved.json", &approved);
        let first = c.spawn("protected-step", Some(&approval));
        let second = c.spawn("protected-step", Some(&approval));
        let mut results = [first, second].map(|child| {
            report(child.wait_with_output().unwrap())["status"]
                .as_str()
                .unwrap()
                .to_owned()
        });
        results.sort();
        assert_eq!(results, ["applied", "approval_already_consumed"]);
        assert_eq!(c.call("protected-count", None)["count"], 1);
        assert_eq!(
            c.call("protected-lookup", Some(&p))["decisionRef"],
            "owner:allow-one"
        );
        assert_eq!(
            c.call("protected-step", Some(&approval))["status"],
            "approval_already_consumed"
        );
        assert_eq!(
            c.call("verify", Some(&receipt))["status"],
            "correlation_conflict"
        );
        // A positive parent approval fence with a pre-consumption adjunct can never reopen
        // as eligible, including after offline restoration before aggregate settlement.
        let restored = c.dir.path().join("restored");
        psyche_store::prepare_data_dir(&restored).unwrap();
        for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
            database_snapshot(&home.join(name), &restored.join(name));
        }
        fs::copy(&pending_snapshot, restored.join(protected_name)).unwrap();
        let mut recovery = conf.clone();
        recovery["data_dir"] = json!(restored);
        fs::write(&c.config, toml::to_string(&recovery).unwrap()).unwrap();
        assert_eq!(
            c.call("protected-step", Some(&approval))["status"],
            "storage_unavailable"
        );
        assert_eq!(c.call("protected-count", None)["count"], 0);
        // Hold a live writer between its parent and adjunct commits using the same split
        // snapshot. Both a duplicate writer and a parent reader must wait for its outcome.
        let writer = fs::File::open(&restored).unwrap();
        writer.lock().unwrap();
        let mut duplicate = c.spawn("protected-step", Some(&approval));
        let mut reader = c.spawn("lookup", Some(&packet_file));
        thread::sleep(Duration::from_millis(200));
        assert!(duplicate.child.try_wait().unwrap().is_none());
        assert!(reader.child.try_wait().unwrap().is_none());
        let committed = restored.join("committed.sqlite3");
        database_snapshot(&home.join(protected_name), &committed);
        fs::rename(committed, restored.join(protected_name)).unwrap();
        drop(writer);
        assert_eq!(
            report(duplicate.wait_with_output().unwrap())["status"],
            "approval_already_consumed"
        );
        assert_eq!(
            report(reader.wait_with_output().unwrap())["protectedStepDigest"],
            commitment
        );
        assert_eq!(c.call("protected-count", None)["count"], 1);
        fs::copy(&pending_snapshot, restored.join(protected_name)).unwrap();
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        let receipt = c.file("approved-terminal.json", &c.settle(&pair["result"]));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        let parent_db = rusqlite::Connection::open(&parent_path).unwrap();
        let commitments = parent_db
            .prepare("SELECT digest FROM protected_commitments WHERE execution=? ORDER BY phase")
            .unwrap()
            .query_map([pair["executionId"].as_str().unwrap()], |r| {
                r.get::<_, String>(0)
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let terminal: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        assert_eq!(
            commitments,
            [
                commitment.clone(),
                format!("sha256:{}", digest_of(&approved)),
                format!("sha256:{}", digest_of(&terminal))
            ]
        );
        drop(parent_db);
        conf["extensions"]["psyche.automation.protected-step.v1"]["enabled"] = json!(false);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        assert_eq!(c.call("protected-lookup", Some(&p))["status"], "applied");
        assert_eq!(c.call("protected-count", None)["count"], 1);
        assert_eq!(
            c.call("protected-step", Some(&p))["status"],
            "admissions_disabled"
        );
        // Cold restore with a missing or older adjunct refuses the stored terminal even
        // though both authenticated workers and the original aggregate receipt are intact.
        fs::remove_file(restored.join("automation.sqlite3")).unwrap();
        database_snapshot(
            &home.join("automation.sqlite3"),
            &restored.join("automation.sqlite3"),
        );
        recovery["extensions"]["psyche.automation.protected-step.v1"]["enabled"] = json!(false);
        fs::write(&c.config, toml::to_string(&recovery).unwrap()).unwrap();
        assert_eq!(
            c.call("lookup", Some(&packet_file))["status"],
            "storage_unavailable"
        );
        assert_eq!(
            c.call("verify", Some(&receipt))["status"],
            "storage_unavailable"
        );
        fs::remove_file(restored.join(protected_name)).unwrap();
        assert_eq!(
            c.call("lookup", Some(&packet_file))["status"],
            "storage_unavailable"
        );
        assert_eq!(
            c.call("verify", Some(&receipt))["status"],
            "storage_unavailable"
        );
        assert!(!restored.join(protected_name).exists());
        database_snapshot(&home.join(protected_name), &restored.join(protected_name));
        assert_eq!(
            c.call("lookup", Some(&packet_file))["protectedStepDigest"],
            commitment
        );
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        assert_eq!(c.call("protected-count", None)["count"], 1);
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
    #[test]
    fn rehearsal_requires_distinct_owner_bound_checks_and_preserved_inputs() {
        use psyche_core::digest::Sha256Digest;
        use psyche_runtime::finite::{Control, Snapshot};
        use psyche_runtime::rehearsal::{Attempt, Conditions, Measurements, Verdict, compare};

        let hash = Sha256Digest::from_raw_bytes;
        let input = r#"{"version":1,"name":"field-notes","account":{"required":true}}"#;
        let original = input.as_bytes();
        let expected = r#"{"mode":"local","name":"field-notes","version":2}"#;
        let check = installed_check(expected, None);
        let transform = |strategy: &str| {
            let body = json!({"profile":"psyche.rehearsal.read-only.v1","scenario":"startup",
                "strategy":strategy,"attempt":hash(strategy.as_bytes()),"input":input,"inputDigest":hash(original)});
            let output =
                assert_cmd::Command::new(assert_cmd::cargo::cargo_bin!("psyche-rehearsal-worker"))
                    .env_clear()
                    .write_stdin(format!("{body}\n"))
                    .assert()
                    .success();
            let out: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
            assert_eq!(out["attempt"], body["attempt"]);
            out["artifact"].as_str().unwrap().to_owned()
        };
        let first = transform("direct");
        let second = transform("staged");
        let proposed = expected.as_bytes();
        let (agreement, a, ra, _) = check(11, &first, None);
        let (_, b, rb, _) = check(12, &second, None);
        let (_, invalid, bad, _) = check(13, input, None);
        let conditions = Conditions {
            original: hash(original),
            inputs: hash(b"snapshot"),
            runtime: hash(b"disposable-read-only-v1"),
            policy: hash(b"staging-only"),
            elapsed_limit_ms: 1000,
            memory_limit_bytes: 65536,
        };
        let snapshot = Snapshot {
            revision: agreement.key(),
            now: OffsetDateTime::now_utc(),
            control: Control::Active,
            checks: 2,
            repairs: 0,
        };
        // Supervisor measurements below are controlled inputs. The worker
        // outputs and the two signed checker settlements are independent.
        let measured = Measurements {
            elapsed_ms: 80,
            peak_bytes: 4096,
            interrupted: hash(b"partial"),
            recovered: hash(proposed),
            recovery_receipt: hash(b"interruption-a"),
        };
        let mut direct = Attempt {
            retained: None,
            conditions: &conditions,
            implementation: hash(b"direct"),
            measurement: measured.clone(),
            history: &a,
            registration: &ra,
            current: Some(&ra.scope),
            bytes: first.as_bytes(),
        };
        let mut staged = Attempt {
            bytes: second.as_bytes(),
            implementation: hash(b"staged"),
            measurement: Measurements {
                interrupted: hash(original),
                recovery_receipt: hash(b"interruption-b"),
                ..measured
            },
            history: &b,
            registration: &rb,
            current: Some(&rb.scope),
            ..direct.clone()
        };
        direct.retained = Some(direct.fingerprint().unwrap());
        assert!(compare(&agreement, &snapshot, [&direct, &staged]).is_err());
        staged.retained = Some(staged.fingerprint().unwrap());
        // A proposal borrows the retained bytes, so temporary attempt
        // wrappers can go away before the caller inspects the comparison.
        let report = compare(&agreement, &snapshot, [&direct.clone(), &staged]).unwrap();
        assert_eq!(
            report.verdicts(),
            [Verdict::OriginalChanged, Verdict::Passed]
        );
        let selected = report.proposal().unwrap();
        assert_eq!(selected.bytes(), proposed);
        assert_eq!(
            selected.key(),
            compare(&agreement, &snapshot, [&staged, &direct])
                .unwrap()
                .proposal()
                .unwrap()
                .key()
        );
        assert!(compare(&agreement, &snapshot, [&staged, &staged]).is_err());
        let mut changed = staged.clone();
        changed.measurement = direct.measurement.clone();
        changed.measurement.recovery_receipt = hash(b"unregistered");
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        changed = staged.clone();
        changed.measurement.recovered = hash(b"wrong");
        changed.retained = Some(changed.fingerprint().unwrap());
        let lost = compare(&agreement, &snapshot, [&direct, &changed]).unwrap();
        assert_eq!(lost.verdicts()[1], Verdict::RecoveryMismatch);
        assert!(lost.proposal().is_none());
        let mut tie = direct.clone();
        tie.measurement.interrupted = hash(original);
        tie.retained = Some(tie.fingerprint().unwrap());
        let tied = compare(&agreement, &snapshot, [&tie, &staged]).unwrap();
        assert_eq!(tied.verdicts(), [Verdict::Passed; 2]);
        assert!(tied.proposal().is_none());
        changed = staged.clone();
        changed.bytes = original;
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        changed = staged.clone();
        changed.current = None;
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        let mut drift = rb.scope.clone();
        drift.dependencies = hash(b"later");
        changed.current = Some(&drift);
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        let mut foreign = conditions.clone();
        foreign.inputs = hash(b"other");
        changed = staged.clone();
        changed.conditions = &foreign;
        changed.retained = Some(changed.fingerprint().unwrap());
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        changed = staged.clone();
        changed.implementation = direct.implementation.clone();
        changed.retained = Some(changed.fingerprint().unwrap());
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        changed = staged.clone();
        changed.measurement.peak_bytes = 65537;
        assert!(compare(&agreement, &snapshot, [&direct, &changed]).is_err());
        changed.retained = Some(changed.fingerprint().unwrap());
        let over = compare(&agreement, &snapshot, [&direct, &changed]).unwrap();
        assert_eq!(over.verdicts()[1], Verdict::OverBudget);
        assert!(over.proposal().is_none());
        let mut mismatch = Attempt {
            history: &invalid,
            registration: &bad,
            current: Some(&bad.scope),
            bytes: original,
            ..staged.clone()
        };
        mismatch.retained = Some(mismatch.fingerprint().unwrap());
        assert_eq!(
            compare(&agreement, &snapshot, [&direct, &mismatch])
                .unwrap()
                .verdicts()[1],
            Verdict::Mismatch
        );
        let exhausted = Snapshot {
            repairs: 1,
            ..snapshot
        };
        assert!(
            compare(&agreement, &exhausted, [&direct, &staged])
                .unwrap()
                .proposal()
                .is_none()
        );
        let paused = Snapshot {
            control: Control::Paused,
            ..snapshot
        };
        assert!(compare(&agreement, &paused, [&direct, &staged]).is_err());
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

    #[cfg(target_os = "macos")]
    #[test]
    fn rehearsal_checks_both_fresh_embodiments_under_one_accepted_subject() {
        use psyche_core::digest::Sha256Digest;
        use psyche_runtime::{
            automation::checker::Scope,
            finite::{Control, Mapping, Snapshot},
            rehearsal::{
                Attempt, Conditions, Measurements, SubjectAttempt, Verdict, compare,
                compare_subject,
            },
        };

        let hash = Sha256Digest::from_raw_bytes;
        let owner = repeated_subject();
        let expected = "account=optional\n";
        let check = installed_check(expected, Some(owner.clone()));
        let (agreement, a, ra, _) = check(21, expected, None);
        let (again, b, rb, _) = check(22, expected, None);
        assert_eq!(agreement.key(), again.key());
        assert_ne!(ra.scope.familiar, rb.scope.familiar);
        let snapshot = Snapshot {
            revision: agreement.key(),
            now: OffsetDateTime::now_utc(),
            control: Control::Active,
            checks: 2,
            repairs: 0,
        };
        // The signed checker evidence is real. The supervisor and active
        // owner reads here are controlled inputs, independent of the worker.
        let conditions = Conditions {
            original: hash(b"account=required\n"),
            inputs: hash(b"snapshot"),
            runtime: hash(b"runtime"),
            policy: hash(b"read-only"),
            elapsed_limit_ms: 1000,
            memory_limit_bytes: 65536,
        };
        let mut direct = Attempt {
            retained: None,
            conditions: &conditions,
            implementation: hash(b"direct"),
            measurement: Measurements {
                elapsed_ms: 80,
                peak_bytes: 4096,
                interrupted: hash(b"partial"),
                recovered: hash(expected.as_bytes()),
                recovery_receipt: hash(b"direct-interruption"),
            },
            history: &a,
            registration: &ra,
            current: Some(&ra.scope),
            bytes: expected.as_bytes(),
        };
        let mut staged = Attempt {
            implementation: hash(b"staged"),
            history: &b,
            registration: &rb,
            current: Some(&rb.scope),
            measurement: Measurements {
                interrupted: conditions.original.clone(),
                recovery_receipt: hash(b"staged-interruption"),
                ..direct.measurement.clone()
            },
            ..direct.clone()
        };
        direct.retained = Some(direct.fingerprint().unwrap());
        staged.retained = Some(staged.fingerprint().unwrap());
        let mapping = |s: &Scope| Mapping {
            packet: s.packet.clone(),
            embodiment: s.familiar.clone(),
            owner: owner.clone(),
        };
        let first = mapping(&ra.scope);
        let second = mapping(&rb.scope);
        let left = SubjectAttempt {
            attempt: &direct,
            registered: &first,
            current: Some(&first),
        };
        let right = SubjectAttempt {
            attempt: &staged,
            registered: &second,
            current: Some(&second),
        };
        assert!(compare(&agreement, &snapshot, [&direct, &staged]).is_err());
        let report = compare_subject(&agreement, &snapshot, [left, right]).unwrap();
        assert_eq!(
            report.verdicts(),
            [Verdict::OriginalChanged, Verdict::Passed]
        );
        let selected = report.proposal().unwrap();
        assert_eq!(selected.bytes(), expected.as_bytes());
        let reversed = compare_subject(&agreement, &snapshot, [right, left]).unwrap();
        assert_eq!(reversed.proposal().unwrap().key(), selected.key());

        let refused =
            |other| assert!(compare_subject(&agreement, &snapshot, [left, other]).is_err());
        refused(SubjectAttempt {
            current: None,
            ..right
        });
        refused(SubjectAttempt {
            registered: &first,
            ..right
        });
        refused(SubjectAttempt {
            current: Some(&first),
            ..right
        });
        let mut changed = second.clone();
        changed.owner.restrictions = hash(b"other");
        refused(SubjectAttempt {
            current: Some(&changed),
            ..right
        });
        refused(SubjectAttempt {
            registered: &changed,
            current: Some(&changed),
            ..right
        });
        let mut drift = rb.scope.clone();
        drift.dependencies = hash(b"later");
        let stale = Attempt {
            current: Some(&drift),
            ..staged.clone()
        };
        refused(SubjectAttempt {
            attempt: &stale,
            ..right
        });
        let mut altered = staged.clone();
        altered.measurement.peak_bytes += 1;
        refused(SubjectAttempt {
            attempt: &altered,
            ..right
        });
        let paused = Snapshot {
            control: Control::Paused,
            ..snapshot
        };
        assert!(compare_subject(&agreement, &paused, [left, right]).is_err());
        let incomplete = Snapshot {
            checks: 1,
            ..snapshot
        };
        assert!(compare_subject(&agreement, &incomplete, [left, right]).is_err());
        let exhausted = Snapshot {
            repairs: 1,
            ..snapshot
        };
        assert!(
            compare_subject(&agreement, &exhausted, [left, right])
                .unwrap()
                .proposal()
                .is_none()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn repeated_subject_requires_a_fresh_owner_mapping_for_each_embodiment() {
        use psyche_core::digest::Sha256Digest;
        use psyche_runtime::finite::{DispatchIdentity, EvidenceState, Mapping};
        let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
        let owner = repeated_subject();
        let check = installed_check("account=optional\n", Some(owner.clone()));
        let (agreement, failed, prior, _) = check(1, "account=required\n", None);
        let (again, last, next, _) = check(2, "account=optional\n", None);
        assert_eq!(agreement.key(), again.key());
        assert_ne!(prior.scope.familiar, next.scope.familiar);
        let mapping = |s: &psyche_runtime::automation::checker::Scope| Mapping {
            packet: s.packet.clone(),
            embodiment: s.familiar.clone(),
            owner: owner.clone(),
        };
        let old = mapping(&prior.scope);
        let active = mapping(&next.scope);
        let now = OffsetDateTime::now_utc();
        let regression = failed
            .assess_subject(&prior, &old, Some((&prior.scope, &old)), now)
            .unwrap();
        let current = Some((&next.scope, &active));
        let after = last.assess_subject(&next, &active, current, now).unwrap();
        assert!(matches!(
            agreement.observe_after(&after, &regression),
            Ok(EvidenceState::Restored { .. })
        ));
        let unknown = last.assess_subject(&next, &active, None, now).unwrap();
        assert_eq!(
            agreement.observe(&unknown, None),
            Ok(EvidenceState::Unknown)
        );
        let exact = last.assess_bound(&next, Some(&next.scope), now).unwrap();
        assert!(agreement.observe(&exact, None).is_err());
        assert!(last.assess_subject(&next, &old, current, now).is_err());
        let mut substituted = active.clone();
        substituted.embodiment = old.embodiment.clone();
        assert!(
            last.assess_subject(&next, &substituted, current, now)
                .is_err()
        );
        let mut changed = active.clone();
        changed.owner.restrictions = hash("other");
        assert!(
            last.assess_subject(&next, &active, Some((&next.scope, &changed)), now)
                .is_err()
        );
        let foreign = last
            .assess_subject(&next, &changed, Some((&next.scope, &changed)), now)
            .unwrap();
        assert!(agreement.observe(&foreign, None).is_err());
        for change in [
            |s: &mut DispatchIdentity| s.proof.push('x'),
            |s: &mut DispatchIdentity| s.audience.push('x'),
            |s: &mut DispatchIdentity| s.identity.push('x'),
            |s: &mut DispatchIdentity| s.revision += 1,
            |s: &mut DispatchIdentity| s.ceiling -= 1,
        ] {
            let mut forged = active.clone();
            change(&mut forged.owner.dispatch);
            assert!(
                last.assess_subject(&next, &forged, Some((&next.scope, &forged)), now)
                    .is_err()
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn restoration_requires_a_later_authenticated_match_on_the_same_target() {
        use psyche_core::digest::Sha256Digest;
        use psyche_runtime::finite::EvidenceState;
        let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
        let check = installed_check("account=optional\n", None);

        let (_, first, initial, _) = check(1, "account=optional\n", None);
        let (agreement, failed, prior, settled) = check(2, "account=required\n", None);
        // A decision at the settlement boundary is ambiguous even with a new receipt.
        let (_, tied, concurrent, _) = check(3, "account=optional\n", Some(settled));
        let (_, last, mut next, _) = check(4, "account=optional\n", None);
        let now = OffsetDateTime::now_utc();
        let before = first
            .assess_bound(&initial, Some(&initial.scope), now)
            .unwrap();
        let regression = failed
            .assess_bound(&prior, Some(&prior.scope), now)
            .unwrap();
        let after = last.assess_bound(&next, Some(&next.scope), now).unwrap();
        let ambiguous = tied
            .assess_bound(&concurrent, Some(&concurrent.scope), now)
            .unwrap();
        assert_eq!(
            agreement.observe_after(&ambiguous, &regression).unwrap(),
            EvidenceState::Stale
        );
        let state = agreement.observe(&regression, None).unwrap();
        let EvidenceState::RegressionObserved {
            ref remediation, ..
        } = state
        else {
            panic!("expected regression")
        };
        assert_eq!(
            agreement.observe_after(&regression, &regression).unwrap(),
            state
        );
        assert_eq!(
            agreement.observe_after(&before, &regression).unwrap(),
            EvidenceState::Stale
        );
        assert_eq!(
            agreement.observe_after(&after, &regression).unwrap(),
            EvidenceState::Restored {
                evidence: after.evidence().clone(),
                remediation: remediation.clone(),
            }
        );
        assert!(agreement.observe_after(&after, &before).is_err());
        let missing = last.assess_bound(&next, None, now).unwrap();
        assert_eq!(
            agreement.observe_after(&missing, &regression).unwrap(),
            EvidenceState::Unknown
        );
        let mut changed = next.scope.clone();
        changed.dependencies = hash("config:2");
        let stale = last.assess_bound(&next, Some(&changed), now).unwrap();
        assert_eq!(
            agreement.observe_after(&stale, &regression).unwrap(),
            EvidenceState::Stale
        );
        next.scope.target = hash("other-target");
        let foreign = last.assess_bound(&next, Some(&next.scope), now).unwrap();
        assert!(agreement.observe_after(&foreign, &regression).is_err());
        next.scope.target = prior.scope.target.clone();
        next.scope.agreement = hash("superseding agreement");
        let superseded = last.assess_bound(&next, Some(&next.scope), now).unwrap();
        assert!(agreement.observe_after(&superseded, &regression).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn checker_requires_preexisting_unchanged_evidence_and_applicable_owner_context() {
        use psyche_core::digest::{Sha256Digest, digest as commitment};
        use psyche_runtime::automation::checker::{Finding, Registration, Scope, reopen};
        use psyche_runtime::finite::{Control, EvidenceState, Response, Snapshot};
        for matches in [true, false] {
            let mut c = Case::new();
            let (digest_path, verifier_path) = installed_workers();
            let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
            let project = c.dir.path().join("psyche-input.txt");
            fs::write(&project, "account=optional\n").unwrap();
            let text = fs::read_to_string(&project).unwrap();
            let expected = text_digest(if matches { &text } else { "account=required\n" });
            let packet = outcome_packet(&c, &enrollment, &text, &expected);
            let binding = &packet["executionBinding"];
            let hash = |s: &str| Sha256Digest::from_raw_bytes(s.as_bytes());
            let mut scope = Scope {
                packet: commitment(&packet).unwrap(),
                principal: commitment(&("psyche.automation.v1", &binding["principal"])).unwrap(),
                familiar: commitment(&binding["familiar"]).unwrap(),
                agreement: hash("first-run:1"),
                boundaries: hash("local:1"),
                criteria: hash("exact-bytes:1"),
                dependencies: hash("config:1,platform:1"),
                target: hash("project:psyche-input.txt:1"),
                artifact: hash(&text),
                expected: Sha256Digest::parse(&expected).unwrap(),
                workers: commitment(&enrollment).unwrap(),
                max_age_seconds: 600.try_into().unwrap(),
            };
            let agreement = finite_agreement(&c, &mut scope, None);
            c.receipt["packet"] = packet.clone();
            let packet_file = c.file("checker.json", &packet);
            let config = psyche_config::load_path(&c.config).unwrap();
            let fabricated = json!({"source":"compat@1", "artifact":digest(b"never checked"), "verdict":"regression"});
            assert!(reopen(&config, &canonical_bytes(&fabricated).unwrap()).is_err());
            assert_eq!(
                pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
                json!([0, 0])
            );
            let first = c.call("adopt", Some(&packet_file));
            assert_eq!(first["status"], "result_available", "{first}");
            let result = &first["result"];
            let terminal = if matches {
                c.settle(result)
            } else {
                c.settle_with(result, Some(&failed_outcome()))
            };
            let bytes = canonical_bytes(&terminal).unwrap();
            // Even a correctly signed terminal cannot bootstrap its own retention.
            assert!(reopen(&config, &bytes).is_err());
            assert_eq!(c.call("lookup", Some(&packet_file)), first);
            let receipt = c.file("checker-receipt.json", &terminal);
            let verified = c.call("verify", Some(&receipt));
            assert_eq!(verified["status"], "verified", "{verified}");
            let mut registration = Registration {
                scope: scope.clone(),
                execution: first["executionId"].as_str().unwrap().to_owned(),
                receipt: verified["receiptId"].as_str().unwrap().to_owned(),
                terminal: commitment(&terminal).unwrap(),
            };
            // A second signature over the same execution cannot replace the first receipt.
            let mut other_id = verified["receiptId"].as_str().unwrap().to_owned();
            let last = other_id.pop().unwrap();
            other_id.push(if last == '1' { '2' } else { '1' });
            c.receipt["baseReceipt"]["receiptId"] = json!(other_id);
            c.receipt["receiptEvidence"]["receiptId"] = json!(other_id);
            let other = if matches {
                c.settle(result)
            } else {
                c.settle_with(result, Some(&failed_outcome()))
            };
            assert!(reopen(&config, &canonical_bytes(&other).unwrap()).is_err());
            assert_eq!(c.call("lookup", Some(&packet_file)), verified);
            let history = reopen(&config, &bytes).unwrap();
            let now = OffsetDateTime::now_utc();
            let finding = history.assess(&registration, Some(&scope), now).unwrap();
            if matches {
                assert_eq!(finding, Finding::Match);
            } else {
                assert!(matches!(finding, Finding::Mismatch(_)));
            }
            let assessment = history
                .assess_bound(&registration, Some(&scope), now)
                .unwrap();
            let state = agreement.observe(&assessment, None).unwrap();
            let snapshot = Snapshot {
                revision: agreement.key(),
                now,
                control: Control::Active,
                checks: 0,
                repairs: 0,
            };
            let eligibility = agreement.eligibility(&state, Some(&snapshot)).unwrap();
            assert_eq!(eligibility.checks_remaining, 3);
            if matches {
                assert!(matches!(state, EvidenceState::Current { .. }));
                assert_eq!(eligibility.response, None);
                let remediation = hash("existing remediation");
                let same_evidence = EvidenceState::RegressionObserved {
                    evidence: assessment.evidence().clone(),
                    remediation: remediation.clone(),
                };
                assert_eq!(
                    agreement
                        .observe(&assessment, Some(&same_evidence))
                        .unwrap(),
                    EvidenceState::Stale
                );
                // Summary digests do not prove the order of two observations.
                let unordered_regression = EvidenceState::RegressionObserved {
                    evidence: hash("different evidence"),
                    remediation: remediation.clone(),
                };
                assert_eq!(
                    agreement
                        .observe(&assessment, Some(&unordered_regression))
                        .unwrap(),
                    EvidenceState::Stale
                );
            } else {
                assert!(matches!(state, EvidenceState::RegressionObserved { .. }));
                assert_eq!(eligibility.response, Some(Response::RequestAuthorization));
            }
            registration.scope.agreement = hash("different accepted agreement");
            let wrong_agreement = history
                .assess_bound(&registration, Some(&registration.scope), now)
                .unwrap();
            assert!(agreement.observe(&wrong_agreement, Some(&state)).is_err());
            registration.scope = scope.clone();
            let unavailable = history.assess_bound(&registration, None, now).unwrap();
            assert_eq!(
                agreement.observe(&unavailable, Some(&state)).unwrap(),
                EvidenceState::Unknown
            );
            let mut changed_dependency = scope.clone();
            changed_dependency.dependencies = hash("config:2,platform:1");
            let stale = history
                .assess_bound(&registration, Some(&changed_dependency), now)
                .unwrap();
            assert_eq!(
                agreement.observe(&stale, Some(&state)).unwrap(),
                EvidenceState::Stale
            );
            assert_eq!(
                history.assess(&registration, None, now).unwrap(),
                Finding::Inapplicable
            );
            for time in [
                now - time::Duration::hours(1),
                now + time::Duration::minutes(10),
            ] {
                assert_eq!(
                    history.assess(&registration, Some(&scope), time).unwrap(),
                    Finding::OutsideWindow
                );
            }
            macro_rules! substitute {
                ($($field:ident),+) => {$({
                    let mut current = scope.clone();
                    current.$field = hash("substituted");
                    assert_eq!(history.assess(&registration,Some(&current),now).unwrap(),Finding::Inapplicable);
                })+};
            }
            substitute!(
                packet,
                principal,
                familiar,
                agreement,
                boundaries,
                criteria,
                dependencies,
                target,
                artifact,
                expected,
                workers
            );
            // Even agreement between owner inputs cannot replace signed facts.
            macro_rules! disagree_with_packet {
                ($($field:ident),+) => {$({
                    registration.scope.$field=hash("different");
                    assert_eq!(history.assess(&registration,Some(&registration.scope),now).unwrap(),Finding::Inapplicable);
                    registration.scope=scope.clone();
                })+};
            }
            disagree_with_packet!(packet, principal, familiar, artifact, expected, workers);
            registration.terminal = hash("another receipt");
            assert_eq!(
                history.assess(&registration, Some(&scope), now).unwrap(),
                Finding::Inapplicable
            );
            registration.terminal = commitment(&terminal).unwrap();
            assert_eq!(format!("{registration:?}"), "Registration { .. }");
            let mut altered = terminal.clone();
            altered["result"]["outcome"] = json!(if matches { "failed" } else { "succeeded" });
            assert!(reopen(&config, &canonical_bytes(&altered).unwrap()).is_err());
            let mut forged = terminal.clone();
            forged["packet"]["request"]["text"] = json!("forged");
            assert!(reopen(&config, &canonical_bytes(&forged).unwrap()).is_err());

            let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
            conf["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
            fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
            let restarted = psyche_config::load_path(&c.config).unwrap();
            let replay = reopen(&restarted, &bytes).unwrap();
            assert_eq!(replay.evidence(), history.evidence());
            assert_eq!(
                replay.assess(&registration, Some(&scope), now).unwrap(),
                finding
            );
            registration.execution.push('x');
            assert_eq!(
                replay.assess(&registration, Some(&scope), now).unwrap(),
                Finding::Inapplicable
            );
            registration.execution.pop();
            registration.receipt.push('x');
            assert_eq!(
                replay.assess(&registration, Some(&scope), now).unwrap(),
                Finding::Inapplicable
            );
            registration.receipt.pop();
            registration.scope.packet = hash("another attempt");
            assert_eq!(
                replay.assess(&registration, Some(&scope), now).unwrap(),
                Finding::Inapplicable
            );
            assert_eq!(
                pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
                json!([1, 1])
            );
            assert_eq!(c.call("protected-count", None)["count"], 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn signed_expectation_mismatch_is_a_terminal_failure_recovered_on_the_original_attempt() {
        let mut c = Case::new();
        let (digest_path, verifier_path) = installed_workers();
        let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
        let text = "Hello, Psyche!\n";
        let observed = text_digest(text);
        let expected = text_digest("the owner signed for different bytes");
        let packet = outcome_packet(&c, &enrollment, text, &expected);
        c.receipt["packet"] = packet.clone();
        let packet_file = c.file("outcome.json", &packet);

        let advertised = pair_count(&c, Some(OUTCOME_PROFILE));
        assert_eq!(advertised["profile"], OUTCOME_PROFILE);
        assert_eq!(advertised["workerEnrollment"], enrollment);
        assert_eq!(advertised["counts"], json!([0, 0]));

        let first = c.call("adopt", Some(&packet_file));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        let i = &packet["invocation"];
        let lanes = result["workers"].as_array().unwrap();
        assert_eq!(result["profile"], "psyche.automation.two-lane-result.v2");
        assert_eq!(result["outcome"], "failed");
        assert_eq!(result["attemptId"], i["attemptId"]);
        assert_eq!(result["invocationKey"], i["invocationKey"]);
        assert_eq!(result["requestDigest"], i["requestDigest"]);
        assert_eq!(result["executionId"], first["executionId"]);
        // The successful sibling is retained beside the failed lane.
        assert_eq!(
            lanes[0],
            json!({"profile": "psyche.automation.worker-outcome.v1", "outcome": "succeeded",
                   "role": "digest", "assignmentDigest": lanes[0]["assignmentDigest"],
                   "outputDigest": observed, "entryDigest": lanes[0]["entryDigest"]})
        );
        assert_eq!(
            lanes[1],
            json!({"profile": "psyche.automation.worker-outcome.v1", "outcome": "failed",
                   "role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"],
                   "predecessorDigest": observed, "entryDigest": lanes[1]["entryDigest"],
                   "failure": {"code": "expectation_mismatch", "expectedDigest": expected,
                               "observedDigest": observed}})
        );
        assert_ne!(lanes[0]["assignmentDigest"], lanes[1]["assignmentDigest"]);
        assert_ne!(lanes[0]["entryDigest"], lanes[1]["entryDigest"]);
        assert_eq!(
            result["failedDependency"],
            json!({"role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"]})
        );
        let data = c.dir.path().join("data");
        let counts = |c: &Case| pair_count(c, Some(OUTCOME_PROFILE))["counts"].clone();
        assert_eq!(counts(&c), json!([1, 1]));
        assert_eq!(retained_roles(&data), ["digest", "verifier"]);

        // Exact replay returns the same bytes and enters no worker.
        assert_eq!(c.call("adopt", Some(&packet_file)), first);
        assert_eq!(c.call("lookup", Some(&packet_file)), first);
        assert_eq!(counts(&c), json!([1, 1]));

        // A receipt that disagrees with the retained outcome cannot settle it.
        // The settlement names no failure class, so any class is a different outcome.
        let mut classed = failed_outcome();
        classed["failureClass"] = json!("runtime_error");
        let mut wrong_reason = failed_outcome();
        wrong_reason["partialFailures"][0]["reason"] = json!("other");
        let mut recovered = failed_outcome();
        recovered["partialFailures"][0]["recovered"] = json!(true);
        let mut unrecorded = failed_outcome();
        unrecorded
            .as_object_mut()
            .unwrap()
            .remove("recoveryDisposition");
        for (name, outcome) in [
            ("succeeded", json!({"disposition": "succeeded"})),
            ("bare", json!({"disposition": "failed"})),
            ("class", classed),
            ("reason", wrong_reason),
            ("recovered", recovered),
            ("unrecorded", unrecorded),
        ] {
            let refused = c.file(name, &c.settle_with(result, Some(&outcome)));
            assert_eq!(
                c.call("verify", Some(&refused))["status"],
                "correlation_conflict",
                "{name}"
            );
        }
        // A failed receipt over a succeeded-looking aggregate is refused as well.
        let mut promoted = result.clone();
        promoted["outcome"] = json!("succeeded");
        promoted.as_object_mut().unwrap().remove("failedDependency");
        let refused = c.file(
            "promoted.json",
            &c.settle_with(&promoted, Some(&json!({"disposition": "succeeded"}))),
        );
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );
        assert_eq!(c.call("lookup", Some(&packet_file)), first);

        let receipt = c.file(
            "failed.json",
            &c.settle_with(result, Some(&failed_outcome())),
        );
        let verified = c.call("verify", Some(&receipt));
        assert_eq!(verified["status"], "verified", "{verified}");
        assert_eq!(&verified["result"], result);
        assert!(verified["receiptId"].is_string());

        // No protected step continues a pair of the outcome profile.
        let now = OffsetDateTime::now_utc();
        let mut pending = json!({"profile":"coven.psyche.protected-step.v1","producerInstance":i["producerInstance"],"invocationId":i["invocationKey"],"attemptId":i["attemptId"],"graphId":first["executionId"],"laneId":lanes[1]["assignmentDigest"],"stepId":"test:marker","operation":"record-fixture-marker","scopeDigest":"ab".repeat(32),"requestDigest":"cd".repeat(32),"approvalRef":"test:request","decisionRef":null,"phase":"pending","issuedAt":timestamp(now),"expiresAt":timestamp(now+time::Duration::minutes(2)),"authentication":i["authentication"],"integrity":i["integrity"]});
        seal(&mut pending, "opencoven:coven-psyche-protected-step:v1");
        let pending = c.file("pending.json", &pending);
        assert_eq!(
            c.call("protected-step", Some(&pending))["status"],
            "correlation_conflict"
        );
        assert_eq!(c.call("protected-count", None)["count"], 0);

        // Restart with fresh admission disabled reopens both outcomes and the receipt.
        let mut conf: Value = toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        conf["extensions"]["psyche.automation.v1"]["allowFresh"] = json!(false);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        assert_eq!(c.call("lookup", Some(&packet_file)), verified);
        assert_eq!(c.call("adopt", Some(&packet_file)), verified);
        assert_eq!(c.call("verify", Some(&receipt)), verified);
        assert_eq!(counts(&c), json!([1, 1]));

        // A complete restore verifies the same failed aggregate offline.
        let restored = c.dir.path().join("restored");
        psyche_store::prepare_data_dir(&restored).unwrap();
        for name in ["automation.sqlite3", "automation-pair-host.sqlite3"] {
            database_snapshot(&data.join(name), &restored.join(name));
        }
        conf["data_dir"] = json!(restored);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        assert_eq!(c.call("verify", Some(&receipt)), verified);
        assert_eq!(c.call("lookup", Some(&packet_file)), verified);
        assert_eq!(counts(&c), json!([1, 1]));

        // An incomplete restore proves nothing and admits nothing.
        let partial = c.dir.path().join("partial");
        psyche_store::prepare_data_dir(&partial).unwrap();
        database_snapshot(
            &data.join("automation.sqlite3"),
            &partial.join("automation.sqlite3"),
        );
        conf["data_dir"] = json!(partial);
        fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
        for command in ["lookup", "adopt"] {
            assert_eq!(
                c.call(command, Some(&packet_file))["status"],
                "indeterminate"
            );
        }
        assert_eq!(c.call("verify", Some(&receipt))["status"], "indeterminate");
        assert_eq!(counts(&c), json!([0, 0]));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn matching_expectation_succeeds_and_refuses_a_failed_receipt() {
        let mut c = Case::new();
        let (digest_path, verifier_path) = installed_workers();
        let enrollment = enroll(&c, OUTCOME_KEY, digest_path, verifier_path);
        let text = "Hello, Psyche!\n";
        let observed = text_digest(text);
        let packet = outcome_packet(&c, &enrollment, text, &observed);
        c.receipt["packet"] = packet.clone();
        let packet_file = c.file("outcome.json", &packet);
        let first = c.call("adopt", Some(&packet_file));
        assert_eq!(first["status"], "result_available", "{first}");
        let result = &first["result"];
        assert_eq!(result["outcome"], "succeeded");
        assert!(result.get("failedDependency").is_none());
        for lane in result["workers"].as_array().unwrap() {
            assert_eq!(lane["outcome"], "succeeded");
            assert_eq!(lane["outputDigest"], observed);
            assert!(lane.get("failure").is_none());
        }
        let refused = c.file(
            "failed.json",
            &c.settle_with(result, Some(&failed_outcome())),
        );
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );
        let receipt = c.file("receipt.json", &c.settle(result));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        assert_eq!(
            pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
            json!([1, 1])
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn outcome_profile_needs_its_own_enrollment_and_leaves_the_original_pair_unchanged() {
        let mut c = Case::new();
        let (digest_path, verifier_path) = installed_workers();
        let enrollment = enroll(&c, ORIGINAL_KEY, digest_path, verifier_path);
        let text = "Hello, Psyche!\n";
        let outcome = outcome_packet(&c, &enrollment, text, &text_digest("other"));
        let outcome_file = c.file("outcome.json", &outcome);

        // Enrolling the original pair admits and advertises only the original pair.
        assert_eq!(
            c.call("adopt", Some(&outcome_file))["status"],
            "trust_unavailable"
        );
        for profile in [OUTCOME_PROFILE, "coven.psyche.two-lane-digest.v3"] {
            assert_eq!(pair_count(&c, Some(profile))["status"], "trust_unavailable");
        }
        assert_eq!(pair_count(&c, None)["counts"], json!([0, 0]));
        assert!(!c.dir.path().join("data/automation.sqlite3").exists());

        // Malformed outcome requests are refused before any trust decision.
        for (name, request) in [
            (
                "unsigned",
                json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text}),
            ),
            (
                "short",
                json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text, "expectedDigest": "sha256:00"}),
            ),
            (
                "extra",
                json!({"profile": OUTCOME_PROFILE, "operation": "sha256-then-verify", "text": text, "expectedDigest": text_digest(text), "retry": true}),
            ),
            (
                "operation",
                json!({"profile": OUTCOME_PROFILE, "operation": "sha256", "text": text, "expectedDigest": text_digest(text)}),
            ),
            (
                "crossed",
                json!({"profile": "coven.psyche.two-lane-digest.v1", "operation": "sha256-then-verify", "text": text, "expectedDigest": text_digest(text)}),
            ),
        ] {
            let mut packet = outcome.clone();
            packet["request"] = request;
            packet_sign(&mut packet);
            let file = c.file(name, &packet);
            let status = c.call("adopt", Some(&file))["status"].clone();
            assert!(
                status == "invalid_packet" || status == "grant_denied",
                "{name}: {status}"
            );
        }

        // The original pair keeps its exact result shape and refuses a failed receipt.
        let original = pair_packet(&c, enrollment.clone());
        c.receipt["packet"] = original.clone();
        let original_file = c.file("original.json", &original);
        let pair = c.call("adopt", Some(&original_file));
        assert_eq!(pair["status"], "result_available", "{pair}");
        let result = &pair["result"];
        let observed = result["outputDigest"].clone();
        assert_eq!(result["profile"], "psyche.automation.two-lane-result.v1");
        assert!(result.get("outcome").is_none() && result.get("failedDependency").is_none());
        let lanes = result["workers"].as_array().unwrap();
        assert_eq!(
            lanes[0],
            json!({"role": "digest", "assignmentDigest": lanes[0]["assignmentDigest"],
                   "outputDigest": observed, "entryDigest": lanes[0]["entryDigest"]})
        );
        assert_eq!(
            lanes[1],
            json!({"role": "verifier", "assignmentDigest": lanes[1]["assignmentDigest"],
                   "outputDigest": observed, "predecessorDigest": observed,
                   "entryDigest": lanes[1]["entryDigest"]})
        );
        let refused = c.file(
            "failed.json",
            &c.settle_with(result, Some(&failed_outcome())),
        );
        assert_eq!(
            c.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );
        let receipt = c.file("receipt.json", &c.settle(result));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        assert_eq!(pair_count(&c, None)["counts"], json!([1, 1]));

        // The single-digest profile refuses a failed receipt too.
        let single = Case::new();
        let p = single.file("packet.json", &single.receipt["packet"]);
        let digest_result = single.call("adopt", Some(&p))["result"].clone();
        let refused = single.file(
            "failed.json",
            &single.settle_with(&digest_result, Some(&failed_outcome())),
        );
        assert_eq!(
            single.call("verify", Some(&refused))["status"],
            "correlation_conflict"
        );

        // Enrolling only the outcome profile does not admit the original pair.
        let mut only = Case::new();
        let enrollment = enroll(&only, OUTCOME_KEY, digest_path, verifier_path);
        let original = pair_packet(&only, enrollment);
        only.receipt["packet"] = original.clone();
        let original_file = only.file("original.json", &original);
        assert_eq!(
            only.call("adopt", Some(&original_file))["status"],
            "trust_unavailable"
        );
        assert_eq!(pair_count(&only, None)["status"], "trust_unavailable");
    }

    /// Every way a worker can fail to complete leaves the attempt indeterminate, with the
    /// entry counted once and nothing retained for the faulty lane.
    #[cfg(target_os = "macos")]
    #[test]
    fn incomplete_worker_observations_stay_indeterminate_and_never_reenter() {
        let (digest_path, verifier_path) = installed_workers();
        let fault = fault_worker();
        // (pair profile uses the outcome frame, fault, the signed expectation matches)
        let mut cases = Vec::new();
        for versioned in [false, true] {
            for mode in [
                "exit-nonzero",
                "silent",
                "malformed",
                "crossed",
                "frame-then-nonzero",
                "trailing",
            ] {
                cases.push((versioned, mode, false));
            }
        }
        // A worker's claim alone never creates or erases a failure.
        cases.push((true, "forged-failure", true));
        cases.push((true, "forged-success", false));
        cases.push((true, "hang", false));
        for (versioned, mode, matches) in cases {
            let mut c = Case::new();
            let key = if versioned { OUTCOME_KEY } else { ORIGINAL_KEY };
            let enrollment = enroll(&c, key, digest_path, &fault);
            let text = format!("diagnostic fault:{mode}");
            let packet = if versioned {
                let expected = if matches {
                    text_digest(&text)
                } else {
                    text_digest("other")
                };
                outcome_packet(&c, &enrollment, &text, &expected)
            } else {
                let mut packet = pair_packet(&c, enrollment);
                packet["request"]["text"] = json!(text);
                packet_sign(&mut packet);
                packet
            };
            c.receipt["packet"] = packet.clone();
            let file = c.file("packet.json", &packet);
            let name = format!("{mode} versioned={versioned}");
            let profile = versioned.then_some(OUTCOME_PROFILE);
            let first = c.call("adopt", Some(&file));
            assert_eq!(first["status"], "indeterminate", "{name}: {first}");
            assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
            assert_eq!(pair_count(&c, profile)["counts"], json!([1, 1]), "{name}");
            let data = c.dir.path().join("data");
            assert_eq!(retained_roles(&data), ["digest"], "{name}");
            // Replay and lookup reopen the same unresolved attempt without another entry.
            assert_eq!(c.call("adopt", Some(&file)), first, "{name}");
            assert_eq!(c.call("lookup", Some(&file)), first, "{name}");
            assert_eq!(pair_count(&c, profile)["counts"], json!([1, 1]), "{name}");
            assert_eq!(retained_roles(&data), ["digest"], "{name}");
        }

        // A faulty first lane never admits the verifier.
        let mut c = Case::new();
        let enrollment = enroll(&c, OUTCOME_KEY, &fault, verifier_path);
        let text = "diagnostic fault:exit-nonzero";
        let packet = outcome_packet(&c, &enrollment, text, &text_digest("other"));
        c.receipt["packet"] = packet.clone();
        let file = c.file("packet.json", &packet);
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{first}");
        assert_eq!(c.call("adopt", Some(&file)), first);
        assert_eq!(
            pair_count(&c, Some(OUTCOME_PROFILE))["counts"],
            json!([1, 0])
        );
        assert!(retained_roles(&c.dir.path().join("data")).is_empty());
    }

    /// #99. The reservation permit enters no lane. Each worker assignment is admitted on its
    /// own, and only by the producer's fresh answer to that exact assignment.
    #[cfg(target_os = "macos")]
    #[test]
    fn each_worker_assignment_needs_its_own_exact_admission() {
        const ADMISSION: &str = "coven.psyche.worker-admission.v1";
        let (digest_path, verifier_path) = installed_workers();
        let setup = |lanes: [Lane; 2]| {
            let mut c = Case::new();
            let enrollment = enroll(&c, ORIGINAL_KEY, digest_path, verifier_path);
            let packet = pair_packet(&c, enrollment);
            c.receipt["packet"] = packet.clone();
            let file = c.file("packet.json", &packet);
            c.lanes.set(lanes);
            (c, file)
        };

        // Admitted: one challenge per lane, each naming exactly the assignment it enters.
        let (c, file) = setup([Lane::Admit; 2]);
        assert_eq!(pair_count(&c, None)["workerAdmission"], ADMISSION);
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "result_available", "{first}");
        let asked = c.asked.lock().unwrap().clone();
        let lanes = &first["result"]["workers"];
        let dependencies = [
            Value::Null,
            json!(format!("sha256:{}", digest_of(&lanes[0]))),
        ];
        assert_eq!(asked.len(), 2);
        for (index, role) in ["digest", "verifier"].into_iter().enumerate() {
            let nonce = asked[index]["nonce"].as_str().unwrap();
            assert!(nonce.len() == 64 && nonce.bytes().all(|b| b"0123456789abcdef".contains(&b)));
            assert_eq!(
                asked[index],
                json!({
                    "status": "worker_admission_challenge",
                    "nonce": nonce,
                    "executionId": first["executionId"],
                    "role": role,
                    "assignmentDigest": lanes[index]["assignmentDigest"],
                    "dependency": dependencies[index]
                })
            );
        }
        assert_ne!(asked[0]["nonce"], asked[1]["nonce"]);
        // Reopening the result asks the producer for nothing.
        assert_eq!(c.call("adopt", Some(&file)), first);
        assert!(c.asked.lock().unwrap().is_empty());
        assert_eq!(pair_count(&c, None)["counts"], json!([1, 1]));

        // Refused: a withheld answer, or any answer that is not this assignment's own.
        let mut cases = vec![([Lane::Admit, Lane::ReplayFirst], [1, 0])];
        for refusal in [
            Lane::Withhold,
            Lane::Expired,
            Lane::WrongNonce,
            Lane::OtherRole,
            Lane::OtherAssignment,
            Lane::OtherDependency,
            Lane::OtherExecution,
            Lane::ReservationPermit,
            Lane::ReservationDomain,
        ] {
            cases.push(([refusal, Lane::Admit], [0, 0]));
            cases.push(([Lane::Admit, refusal], [1, 0]));
        }
        for (answers, counts) in cases {
            let (c, file) = setup(answers);
            let name = format!("{answers:?}");
            let first = c.call("adopt", Some(&file));
            assert_eq!(first["status"], "indeterminate", "{name}: {first}");
            assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
            // The refused lane was asked for once. No later lane was asked for at all.
            let asked = c.asked.lock().unwrap().len();
            assert_eq!(asked, if counts == [0, 0] { 1 } else { 2 }, "{name}");
            assert_eq!(pair_count(&c, None)["counts"], json!(counts), "{name}");
            let data = c.dir.path().join("data");
            if counts == [0, 0] {
                // The refused first lane left no claim behind.
                assert!(
                    !data.join("automation-pair-host.sqlite3").exists(),
                    "{name}"
                );
            } else {
                assert_eq!(retained_roles(&data), ["digest"], "{name}");
            }
            // A producer that would now admit is never asked again, with fresh admission
            // on or off. The refused lane stays unentered.
            c.lanes.set([Lane::Admit; 2]);
            for allow_fresh in [true, false] {
                let mut config: toml::Value =
                    toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
                config["extensions"]["psyche.automation.v1"]
                    .as_table_mut()
                    .unwrap()
                    .insert("allowFresh".to_owned(), toml::Value::Boolean(allow_fresh));
                fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
                assert_eq!(c.call("adopt", Some(&file)), first, "{name}");
                assert!(c.asked.lock().unwrap().is_empty(), "{name}");
                assert_eq!(c.call("lookup", Some(&file)), first, "{name}");
                assert_eq!(pair_count(&c, None)["counts"], json!(counts), "{name}");
            }
        }
    }

    /// Terminations committed by the host, read independently of the runtime.
    #[cfg(target_os = "macos")]
    fn terminated_roles(data: &Path) -> Vec<(String, String)> {
        let path = data.join("automation-pair-host.sqlite3");
        if !path.exists() {
            return Vec::new();
        }
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let exists: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='terminations')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if !exists {
            return Vec::new();
        }
        let mut statement = db
            .prepare("SELECT role,assignment FROM terminations ORDER BY role")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// #99 row 15. A verified producer stop of the running worker terminates and reaps it,
    /// commits one termination row and reports `worker_terminated` with exit code 4 on every
    /// later read. Any stop that is not exactly this worker's leaves the attempt indeterminate
    /// with no row. Nothing is retried or entered again.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_verified_stop_terminates_only_the_running_worker_it_names() {
        let (digest_path, verifier_path) = installed_workers();
        let fault = fault_worker();
        let setup = |hang_digest: bool, stops: [StopLine; 2]| {
            let mut c = Case::new();
            let enrollment = if hang_digest {
                enroll(&c, ORIGINAL_KEY, &fault, verifier_path)
            } else {
                enroll(&c, ORIGINAL_KEY, digest_path, &fault)
            };
            let mut packet = pair_packet(&c, enrollment);
            packet["request"]["text"] = json!("diagnostic fault:hang");
            packet_sign(&mut packet);
            c.receipt["packet"] = packet.clone();
            let file = c.file("packet.json", &packet);
            c.stops.set(stops);
            (c, file)
        };
        let reopen = |c: &Case, file: &Path, expected: &Value, counts: [u64; 2]| {
            for allow_fresh in [true, false] {
                let mut config: toml::Value =
                    toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
                config["extensions"]["psyche.automation.v1"]
                    .as_table_mut()
                    .unwrap()
                    .insert("allowFresh".to_owned(), toml::Value::Boolean(allow_fresh));
                fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
                assert_eq!(&c.call("adopt", Some(file)), expected);
                assert!(c.asked.lock().unwrap().is_empty());
                assert_eq!(&c.call("lookup", Some(file)), expected);
                assert_eq!(pair_count(c, None)["counts"], json!(counts));
            }
        };

        // The digest lane is stopped while it runs. The verifier is never admitted.
        let (c, file) = setup(true, [StopLine::Valid, StopLine::None]);
        let out = c.spawn("adopt", Some(&file)).wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(4));
        let first = report(out);
        let asked = c.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(
            first,
            json!({
                "status": "worker_terminated",
                "executionId": asked[0]["executionId"],
                "role": "digest",
                "assignmentDigest": asked[0]["assignmentDigest"]
            })
        );
        let data = c.dir.path().join("data");
        assert_eq!(
            terminated_roles(&data),
            [(
                "digest".to_owned(),
                asked[0]["assignmentDigest"].as_str().unwrap().to_owned()
            )]
        );
        assert!(retained_roles(&data).is_empty());
        assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]));
        reopen(&c, &file, &first, [1, 0]);

        // The verifier lane is stopped while it runs. The digest result stays retained.
        let (c, file) = setup(false, [StopLine::None, StopLine::Valid]);
        let first = c.call("adopt", Some(&file));
        let asked = c.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert_eq!(
            first,
            json!({
                "status": "worker_terminated",
                "executionId": asked[1]["executionId"],
                "role": "verifier",
                "assignmentDigest": asked[1]["assignmentDigest"]
            })
        );
        let data = c.dir.path().join("data");
        assert_eq!(retained_roles(&data), ["digest"]);
        assert_eq!(terminated_roles(&data).len(), 1);
        reopen(&c, &file, &first, [1, 1]);

        // Not this worker's stop: the worker is killed as an unexpected exchange, the attempt
        // stays indeterminate and nothing is recorded as a termination.
        for line in [
            StopLine::AdmissionDomain,
            StopLine::AdmissionPermit,
            StopLine::OtherAssignment,
            StopLine::OtherRole,
            StopLine::OtherExecution,
            StopLine::WrongNonce,
            StopLine::Expired,
            StopLine::Garbage,
        ] {
            let (c, file) = setup(true, [line, StopLine::None]);
            let name = format!("{line:?}");
            let first = c.call("adopt", Some(&file));
            assert_eq!(first["status"], "indeterminate", "{name}: {first}");
            assert_eq!(first.as_object().unwrap().len(), 2, "{name}");
            let data = c.dir.path().join("data");
            assert!(terminated_roles(&data).is_empty(), "{name}");
            assert!(retained_roles(&data).is_empty(), "{name}");
            assert_eq!(pair_count(&c, None)["counts"], json!([1, 0]), "{name}");
            reopen(&c, &file, &first, [1, 0]);
        }

        // A producer that stops nothing leaves a hung worker to its deadline, unchanged.
        let (c, file) = setup(true, [StopLine::None, StopLine::None]);
        let first = c.call("adopt", Some(&file));
        assert_eq!(first["status"], "indeterminate", "{first}");
        assert!(terminated_roles(&c.dir.path().join("data")).is_empty());
    }

    /// #99. A role-catalog lane runs through the same executor and needs the same admission.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_role_catalog_lane_needs_its_own_admission_under_the_original_binding() {
        for (answers, counts) in [
            ([Lane::Withhold, Lane::Admit], [0, 0]),
            ([Lane::Admit, Lane::Withhold], [1, 0]),
        ] {
            let mut c = Case::new();
            let (conf, _, packet) = configured_role_catalog(&c);
            fs::write(&c.config, toml::to_string(&conf).unwrap()).unwrap();
            c.receipt["packet"] = packet.clone();
            let p = c.file("role.json", &packet);
            let advertised = pair_count(&c, Some(ROLE_PROFILE));
            assert_eq!(
                advertised["workerAdmission"],
                "coven.psyche.worker-admission.v1"
            );
            c.lanes.set(answers);
            let first = c.call("adopt", Some(&p));
            assert_eq!(first["status"], "indeterminate", "{answers:?}: {first}");
            let asked = c.asked.lock().unwrap().clone();
            assert_eq!(asked.len(), if counts == [0, 0] { 1 } else { 2 });
            assert_eq!(asked[0]["role"], "digest");
            assert_eq!(asked[0]["executionId"], first["executionId"]);
            let data = c.dir.path().join("data");
            let bound = role_bindings(&data);
            assert_eq!(bound.len(), 1);
            assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!(counts));
            // The binding stays, and the withheld lane is never asked for or entered again.
            c.lanes.set([Lane::Admit; 2]);
            assert_eq!(c.call("adopt", Some(&p)), first);
            assert!(c.asked.lock().unwrap().is_empty());
            assert_eq!(c.call("lookup", Some(&p)), first);
            assert_eq!(pair_count(&c, Some(ROLE_PROFILE))["counts"], json!(counts));
            assert_eq!(role_bindings(&data), bound);
        }
    }

    #[test]
    fn single_digest_events_refuse_an_authenticated_pair_before_opening_storage() {
        let c = Case::new();
        let enrollment = json!({
            "digest": {"id": "test:digest", "executableDigest": format!("sha256:{}", "11".repeat(32))},
            "verifier": {"id": "test:verifier", "executableDigest": format!("sha256:{}", "22".repeat(32))}
        });
        let packet = pair_packet(&c, enrollment);
        let packet = c.file("pair.json", &packet);
        let query = c.dir.path().join("unread-query.json");
        assert_eq!(
            c.events_file(&packet, &query),
            json!({"status": "unsupported_event_profile"})
        );
        assert!(!c.dir.path().join("data").exists());
    }

    #[test]
    fn read_only_events_resume_across_restart_and_require_a_signed_terminal() {
        let c = Case::new();
        let capabilities = c.call("host-count", None);
        assert_eq!(
            capabilities["eventProfile"],
            "psyche.automation.events.page.v1"
        );
        assert_eq!(
            capabilities["freshAdmission"],
            "coven.psyche.host-admission.v1"
        );
        assert_eq!(capabilities["count"], 0);
        let packet = c.file("packet.json", &c.receipt["packet"]);
        let mut query = json!({"profile":"psyche.automation.events.request.v1",
            "executionId":"psyche-execution:01K4X7VWMG0000000000000000","cursor":null,"limit":1});
        assert_eq!(c.events(&packet, &query), json!({"status":"not_found"}));
        let result = c.call("adopt", Some(&packet));
        query["executionId"] = result["executionId"].clone();
        let raw_path = c.dir.path().join("bounded-query.json");
        let mut raw = serde_json::to_vec(&query).unwrap();
        raw.resize(4096, b' ');
        fs::write(&raw_path, &raw).unwrap();
        assert_eq!(
            c.events_file(&packet, &raw_path)["profile"],
            "psyche.automation.events.page.v1"
        );
        raw.push(b' ');
        fs::write(&raw_path, &raw).unwrap();
        assert_eq!(
            c.events_file(&packet, &raw_path),
            json!({"status":"invalid_event_request"})
        );
        let first = c.events(&packet, &query);
        let stream = json!({"producerInstance":result["result"]["producerInstance"],
            "attemptId":result["result"]["attemptId"],"invocationKey":result["result"]["invocationKey"],
            "executionId":result["executionId"],"requestDigest":result["result"]["requestDigest"]});
        let id = json!(format!("sha256:{}", digest_of(&stream)));
        assert_eq!(first["stream"], stream);
        assert_eq!(first["streamId"], id);
        assert_eq!(
            first["events"],
            json!([{"streamId":id,"sequence":1,"kind":"reserved"}])
        );
        assert_eq!(first["hasMore"], true);
        let epoch = first["cursor"]["epoch"].as_u64().unwrap();
        query["cursor"] = first["cursor"].clone();
        let second = c.events(&packet, &query);
        assert_eq!(
            second["events"],
            json!([{"streamId":id,"sequence":2,"kind":"result_available"}])
        );
        assert_eq!(second["hasMore"], false);
        assert_eq!(c.events(&packet, &query), second);
        query["cursor"] = second["cursor"].clone();
        assert_eq!(c.events(&packet, &query)["events"], json!([]));
        let receipt = c.file("receipt.json", &c.settle(&result["result"]));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        let third = c.events(&packet, &query);
        assert_eq!(third["after"], 2);
        assert_eq!(
            third["events"],
            json!([{"streamId":id,"sequence":3,"kind":"receipt_verified"}])
        );
        assert_eq!(third["hasMore"], false);
        assert_eq!(third.as_object().unwrap().len(), 7);
        assert_eq!(
            third["cursor"],
            json!({"streamId":id,"sequence":3,"epoch":epoch})
        );
        for (field, value, denial) in [
            ("sequence", json!(4), "cursor_ahead"),
            (
                "streamId",
                json!(format!("sha256:{}", "0".repeat(64))),
                "correlation_conflict",
            ),
            ("epoch", json!(epoch - 1), "cursor_expired"),
        ] {
            let mut bad = query.clone();
            bad["cursor"][field] = value;
            assert_eq!(c.events(&packet, &bad), json!({"status":denial}));
        }
        for (field, value, denial) in [
            ("limit", json!(9), "invalid_event_request"),
            (
                "profile",
                json!("psyche.automation.events.request.v2"),
                "unsupported_event_profile",
            ),
        ] {
            let mut bad = query.clone();
            bad[field] = value;
            assert_eq!(c.events(&packet, &bad), json!({"status":denial}));
        }
        query["cursor"] = Value::Null;
        query["limit"] = json!(8);
        let reset = c.events(&packet, &query);
        assert_eq!(
            reset["events"],
            json!([first["events"][0], second["events"][0], third["events"][0]])
        );
        assert_eq!(c.count(), 1);
        let mut revoked = c.pin.clone();
        revoked["revokedAt"] = json!("2026-09-03T12:00:00Z");
        c.write_config(&revoked);
        assert_eq!(
            c.events(&packet, &query),
            json!({"status":"untrusted_producer"})
        );
    }

    #[test]
    fn event_pages_require_committed_result_and_receipt_evidence() {
        let c = Case::new();
        let packet = c.file("packet.json", &c.receipt["packet"]);
        let first = c.call("adopt", Some(&packet));
        let query = json!({"profile":"psyche.automation.events.request.v1",
            "executionId":first["executionId"],"cursor":null,"limit":8});
        let data = c.dir.path().join("data/automation-host.sqlite3");
        let db = rusqlite::Connection::open(data).unwrap();
        let (entry, result): (i64, Vec<u8>) = db
            .query_row("SELECT entry,result FROM results", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        db.execute("DELETE FROM results", []).unwrap();
        let reserved = c.events(&packet, &query);
        assert_eq!(
            reserved["events"],
            json!([{"kind":"reserved","streamId":reserved["streamId"],"sequence":1}])
        );
        db.execute(
            "INSERT INTO results VALUES (?,?)",
            rusqlite::params![entry, result],
        )
        .unwrap();
        let receipt = c.file("receipt.json", &c.settle(&first["result"]));
        assert_eq!(c.call("verify", Some(&receipt))["status"], "verified");
        db.execute("DELETE FROM results", []).unwrap();
        assert_eq!(
            c.events(&packet, &query),
            json!({"status":"invalid_host_evidence"})
        );
        db.execute(
            "INSERT INTO results VALUES (?,?)",
            rusqlite::params![entry, result],
        )
        .unwrap();
        let ledger =
            rusqlite::Connection::open(c.dir.path().join("data/automation.sqlite3")).unwrap();
        ledger
            .execute("UPDATE terminals SET receipt=?", [b"{}".as_slice()])
            .unwrap();
        assert_eq!(
            c.events(&packet, &query),
            json!({"status":"invalid_packet"})
        );
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn restarted_processes_replay_one_host_entry_and_authenticate_retained_result() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        assert_eq!(c.count(), 0);
        assert_eq!(c.call("lookup", Some(&p))["status"], "not_found");
        let children: Vec<_> = (0..4).map(|_| c.spawn("adopt", Some(&p))).collect();
        let results: Vec<_> = children
            .into_iter()
            .map(|ch| report(ch.wait_with_output().unwrap()))
            .collect();
        let first = c.call("lookup", Some(&p));
        assert_eq!(first["status"], "result_available", "{results:?} {first}");
        assert!(
            results
                .iter()
                .all(|r| r["executionId"] == first["executionId"]),
            "{results:?}, reopened {first}"
        );
        assert_eq!(c.count(), 1);
        let receipt = c.settle(&first["result"]);
        let r = c.file("receipt.json", &receipt);
        assert_eq!(c.call("verify", Some(&r))["status"], "verified");
        assert_eq!(c.call("adopt", Some(&p))["status"], "verified");
        assert_eq!(
            c.call("lookup", Some(&p))["receiptId"],
            receipt["baseReceipt"]["receiptId"]
        );
        let mut other = first["result"].clone();
        other["executionId"] = json!("psyche-execution:01K4X7VWMG0000000000000001");
        let r = c.file("other.json", &c.settle(&other));
        assert_eq!(c.call("verify", Some(&r))["status"], "correlation_conflict");
        let mut revoked = c.pin.clone();
        revoked["revokedAt"] = json!("2026-09-03T12:00:00Z");
        c.write_config(&revoked);
        assert_eq!(c.call("lookup", Some(&p))["status"], "untrusted_producer");
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn signed_divergent_races_preserve_one_request_and_refuse_a_second_key_for_one_attempt() {
        let c = Case::new();
        let original = &c.receipt["packet"];
        let a = c.file("a.json", original);
        let mut other = original.clone();
        other["request"]["text"] = json!("other");
        packet_sign(&mut other);
        let b = c.file("b.json", &other);
        let children = [c.spawn("adopt", Some(&a)), c.spawn("adopt", Some(&b))];
        let results: Vec<_> = children
            .into_iter()
            .map(|ch| report(ch.wait_with_output().unwrap()))
            .collect();
        assert_eq!(
            results
                .iter()
                .filter(|r| r["status"] == "correlation_conflict")
                .count(),
            1,
            "{results:?}"
        );
        let winner = if results[0]["status"] == "correlation_conflict" {
            &b
        } else {
            &a
        };
        assert_eq!(c.call("lookup", Some(winner))["status"], "result_available");
        other["executionBinding"]["base"]["adoptionKey"] = json!("adopt:other");
        packet_sign(&mut other);
        assert_eq!(
            c.call("adopt", Some(&c.file("second-key.json", &other)))["status"],
            "correlation_conflict"
        );
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn process_killed_after_reservation_before_host_entry_remains_indeterminate() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let data = c.dir.path().join("data");
        psyche_store::prepare_data_dir(&data).unwrap();
        let hold = rusqlite::Connection::open(data.join("automation-host.sqlite3")).unwrap();
        hold.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let mut child = c.spawn("adopt", Some(&p));
        let start = Instant::now();
        loop {
            let n = rusqlite::Connection::open_with_flags(
                data.join("automation.sqlite3"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .and_then(|conn| {
                conn.query_row("SELECT count(*) FROM reservations", [], |r| {
                    r.get::<_, i64>(0)
                })
            });
            if n == Ok(1) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "reservation missing"
            );
            thread::sleep(Duration::from_millis(20));
        }
        child.child.kill().unwrap();
        child.wait_with_output().unwrap();
        hold.execute_batch("ROLLBACK").unwrap();
        drop(hold);
        // The locked, empty sqlite file represents the unavailable host. Restoring the absent host permits a real independent count.
        fs::remove_file(data.join("automation-host.sqlite3")).unwrap();
        let replay = c.call("adopt", Some(&p));
        assert_eq!(replay["status"], "indeterminate");
        assert_eq!(c.call("lookup", Some(&p)), replay);
        assert_eq!(c.count(), 0);
    }

    #[test]
    fn fresh_execution_requires_current_producer_response_to_unique_challenge() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let attempt = |reply| {
            report(
                c.spawn_with("adopt", Some(&p), reply)
                    .wait_with_output()
                    .unwrap(),
            )
        };
        assert_eq!(attempt(None)["status"], "live_authorization_required");
        for (reply, expected) in [
            (Reply::WrongNonce, "correlation_conflict"),
            (Reply::OtherRequest, "correlation_conflict"),
            (Reply::Expired, "grant_expired"),
        ] {
            assert_eq!(attempt(Some(reply))["status"], expected);
        }
        let saved = c.dir.path().join("old-permit.json");
        assert_eq!(
            attempt(Some(Reply::WithholdAndRecord(saved.clone())))["status"],
            "live_authorization_unavailable"
        );
        let reused = serde_json::from_slice(&fs::read(saved).unwrap()).unwrap();
        assert_eq!(
            attempt(Some(Reply::Replay(reused)))["status"],
            "correlation_conflict"
        );
        assert!(!c.dir.path().join("data").exists());
        assert_eq!(attempt(Some(Reply::Live))["status"], "result_available");
        assert_eq!(attempt(None)["status"], "result_available");
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn rotation_preserves_verification_only_with_same_original_key_and_covering_window() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let result = c.call("adopt", Some(&p));
        let receipt = c.settle(&result["result"]);
        let r = c.file("receipt.json", &receipt);
        assert_eq!(c.call("verify", Some(&r))["status"], "verified");
        let mut old = c.pin.clone();
        old["validUntil"] = json!(timestamp(
            OffsetDateTime::now_utc() + time::Duration::milliseconds(1)
        ));
        c.write_config(&old);
        let mut config: toml::Value =
            toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        let pins = config["extensions"]["psyche.automation.v1"]["pins"]
            .as_array_mut()
            .unwrap();
        let mut new = pins[0].clone();
        new["keyId"] = toml::Value::String("key:rotation".into());
        new["proofRef"] = toml::Value::String("proof:rotation".into());
        new["publicKeyDerHex"] =
            toml::Value::String(format!("302a300506032b6570032100{}", "22".repeat(32)));
        pins.push(new);
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
        old["validUntil"] = receipt["baseReceipt"]["producedAt"].clone();
        c.write_config(&old);
        assert_eq!(c.call("lookup", Some(&p))["status"], "untrusted_producer");
        assert_eq!(c.count(), 1);
    }
    #[test]
    fn changed_host_indexes_cannot_reopen_or_verify_the_original_receipt() {
        let c = Case::new();
        let packet = &c.receipt["packet"];
        let p = c.file("packet.json", packet);
        let first = c.call("adopt", Some(&p));
        let receipt = c.settle(&first["result"]);
        let r = c.file("receipt.json", &receipt);
        assert_eq!(c.call("verify", Some(&r))["status"], "verified");
        let data = c.dir.path().join("data/automation-host.sqlite3");
        for (column, field) in [
            ("producer", "producerInstance"),
            ("invocation", "invocationKey"),
            ("attempt", "attemptId"),
        ] {
            let db = rusqlite::Connection::open(&data).unwrap();
            let sql = format!("UPDATE entries SET {column}=? WHERE execution=?");
            let id = first["executionId"].as_str().unwrap();
            assert_eq!(db.execute(&sql, ["test:changed", id]).unwrap(), 1);
            drop(db);
            for (cmd, file) in [("lookup", &p), ("adopt", &p), ("verify", &r)] {
                assert_eq!(
                    c.call(cmd, Some(file))["status"],
                    "correlation_conflict",
                    "{column} {cmd}"
                );
            }
            assert_eq!(c.count(), 1);
            let db = rusqlite::Connection::open(&data).unwrap();
            let changed: String = db
                .query_row(
                    &format!("SELECT {column} FROM entries WHERE execution=?"),
                    [id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(changed, "test:changed");
            assert_eq!(
                db.execute(&sql, [packet["invocation"][field].as_str().unwrap(), id])
                    .unwrap(),
                1
            );
            drop(db);
            assert_eq!(c.call("lookup", Some(&p))["status"], "verified");
        }
        assert_eq!(c.count(), 1);
    }
    #[test]
    fn packet_paths_and_nonprivate_stores_refuse_before_reservation() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let link = c.dir.path().join("link");
        symlink(&p, &link).unwrap();
        let fifo = c.dir.path().join("fifo");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        for path in [&link, &fifo, c.dir.path()] {
            assert_eq!(c.call("adopt", Some(path))["status"], "packet_unavailable");
        }
        let data = c.dir.path().join("data");
        assert!(!data.exists());
        fs::create_dir(&data).unwrap();
        fs::set_permissions(&data, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(c.call("adopt", Some(&p))["status"], "storage_unavailable");
        assert_eq!(fs::read_dir(data).unwrap().count(), 0);
    }

    #[test]
    fn valid_signatures_cannot_promote_another_grant_scope_or_audience() {
        let c = Case::new();
        for (path, value) in [
            (
                "/executionBinding/authorization/outcome",
                json!("requires_approval"),
            ),
            (
                "/executionBinding/runtime/descriptorVersion",
                json!("other"),
            ),
            (
                "/executionBinding/familiar/statusAtDecision",
                json!("revoked"),
            ),
            (
                "/executionBinding/capabilities/granted",
                json!(["analysis.read", "artifact.write"]),
            ),
            (
                "/executionBinding/threads/decisionId",
                json!("decision:other"),
            ),
            ("/invocation/audience", json!("elsewhere")),
        ] {
            let mut packet = c.receipt["packet"].clone();
            *packet.pointer_mut(path).unwrap() = value;
            packet_sign(&mut packet);
            let report = c.call("adopt", Some(&c.file("scope.json", &packet)));
            assert!(
                matches!(
                    report["status"].as_str(),
                    Some("grant_denied" | "correlation_conflict" | "invalid_packet")
                ),
                "{path}: {report}"
            );
        }
        assert!(!c.dir.path().join("data").exists());
    }

    #[test]
    fn suspended_admissions_reopen_only_existing_results() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available");
        let mut config: toml::Value =
            toml::from_str(&fs::read_to_string(&c.config).unwrap()).unwrap();
        config["extensions"]["psyche.automation.v1"]
            .as_table_mut()
            .unwrap()
            .insert("allowFresh".to_owned(), toml::Value::Boolean(false));
        fs::write(&c.config, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(c.call("adopt", Some(&p)), first);
        let mut other = c.receipt["packet"].clone();
        other["executionBinding"]["base"]["attemptId"] = json!("attempt.new");
        other["executionBinding"]["base"]["adoptionKey"] = json!("adopt:new");
        packet_sign(&mut other);
        assert_eq!(
            c.call("adopt", Some(&c.file("new.json", &other)))["status"],
            "admissions_disabled"
        );
        assert_eq!(c.count(), 1);
    }

    #[test]
    fn interrupted_result_lookup_preserves_one_observation_and_verifies_after_restore() {
        let c = Case::new();
        let p = c.file("packet.json", &c.receipt["packet"]);
        let first = c.call("adopt", Some(&p));
        assert_eq!(first["status"], "result_available");
        let path = c.dir.path().join("data/automation-host.sqlite3");
        let host = rusqlite::Connection::open(path).unwrap();
        host.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE")
            .unwrap();
        let interrupted = c.call("lookup", Some(&p));
        assert_eq!(interrupted["status"], "indeterminate");
        assert_eq!(interrupted["executionId"], first["executionId"]);
        host.execute_batch("ROLLBACK").unwrap();
        assert_eq!(c.call("adopt", Some(&p)), first);
        assert_eq!(c.count(), 1);
        let r = c.file("receipt.json", &c.settle(&first["result"]));
        assert_eq!(c.call("verify", Some(&r))["status"], "verified");
    }
    #[test]
    fn future_adjunct_and_partial_schema_refuse_without_replacing_data() {
        for sql in [
            "PRAGMA user_version=2",
            "CREATE TABLE interrupted(kept TEXT)",
        ] {
            let c = Case::new();
            let data = c.dir.path().join("data");
            psyche_store::prepare_data_dir(&data).unwrap();
            let path = data.join("automation.sqlite3");
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(sql).unwrap();
            drop(db);
            let before = fs::read(&path).unwrap();
            let p = c.file("packet.json", &c.receipt["packet"]);
            assert_eq!(c.call("adopt", Some(&p))["status"], "storage_unavailable");
            assert_eq!(fs::read(path).unwrap(), before);
            assert!(!data.join("automation-host.sqlite3").exists());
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
