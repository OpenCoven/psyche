//! Offline candidate conformance. Deterministic fixture keys are never trusted by production.
#![cfg(feature = "owner-decision-candidate")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use ed25519_dalek::{Signer, SigningKey};
use psyche_core::{
    contracts::{RecordKind, SchemaKind, approval::ApprovalDecision::*},
    digest::{Sha256Digest as Hash, canonical_bytes, digest},
    id::RecordId,
};
use psyche_store::{Store, owner_decision::*};
use std::{path::Path, process::Command};

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn pins() -> Pins {
    Pins {
        identity: key(1).verifying_key(),
        threads: key(2).verifying_key(),
        coven: key(3).verifying_key(),
        measurement: key(4).verifying_key(),
        reviewer: key(5).verifying_key(),
        owner: "owner:1".into(),
        producer: "coven:1".into(),
    }
}
fn current(msg: &[u8]) -> Result<Vec<Vec<u8>>, Denial> {
    Ok([2, 3]
        .map(|k| key(k).sign(msg).to_bytes().to_vec())
        .to_vec())
}
fn id(kind: RecordKind, n: u64) -> RecordId {
    RecordId::parse(kind, &format!("{}{n:026}", kind.prefix())).unwrap()
}
fn h(n: u8) -> Hash {
    Hash::from_raw_bytes(&[n])
}
fn proposal(i: u8) -> Proposal {
    Proposal {
        objective: h(i),
        intent: id(RecordKind::Intent, i.into()),
        graph: id(RecordKind::Graph, i.into()),
        lane: id(RecordKind::GraphNode, i.into()),
        initiator: "principal:1".into(),
        owner: pins().owner,
        producer: pins().producer,
        native_approval: h(i + 20),
        execution: h(i + 30),
        attempt: id(RecordKind::Attempt, i.into()),
        action: h(i + 40),
        project: h(i + 50),
        revision: h(60),
        measurement: h(61),
        independent_review: h(62),
        scope: h(63),
        authority_revision: h(64),
        expires: 2_000_000_000,
    }
}
fn packet(q: &Proposal, fact: Fact) -> Packet {
    dated(q, fact, 1_700_000_000)
}
fn dated(q: &Proposal, fact: Fact, at: i64) -> Packet {
    let roles = &[
        "identity",
        "threads",
        "coven",
        "measurement_passed",
        "independent_passed",
    ];
    let ids: &[u8] = match fact {
        Fact::Request { .. } => &[1, 2, 3, 4, 5],
        Fact::Consume { .. } => &[2, 3],
        Fact::Revoke { .. } => &[3],
        _ => &[2],
    };
    let mut p = Packet {
        profile: PROFILE.into(),
        approval: q.approval().unwrap(),
        at,
        fact,
        signatures: vec![],
    };
    for &i in ids {
        let msg = p.signing_bytes(roles[usize::from(i) - 1]).unwrap();
        p.signatures.push(key(i).sign(&msg).to_bytes().to_vec());
    }
    p
}
fn packets(i: u8) -> [Packet; 6] {
    let q = proposal(i);
    let r = packet(
        &q,
        Fact::Request {
            proposal: Box::new(q.clone()),
        },
    );
    let request = digest(&r).unwrap();
    let a = packet(
        &q,
        Fact::Answer {
            request: request.clone(),
            owner: q.owner.clone(),
            decision: Approved,
        },
    );
    let answer = digest(&a).unwrap();
    [
        r,
        a,
        packet(
            &q,
            Fact::Answer {
                request: request.clone(),
                owner: q.owner.clone(),
                decision: Denied,
            },
        ),
        packet(
            &q,
            Fact::Consume {
                answer: answer.clone(),
                attempt: q.attempt.clone(),
                action: q.action.clone(),
            },
        ),
        packet(&q, Fact::Acknowledge { answer }),
        packet(&q, Fact::Revoke { request }),
    ]
}
fn raw(p: &Packet) -> Vec<u8> {
    canonical_bytes(p).unwrap()
}
fn send(db: &Path, p: &Packet) -> Result<Outcome, Denial> {
    admit(db, &raw(p), &pins(), current)
}
fn counts(db: &Path) -> [u64; 3] {
    Store::inspect_existing(db, |s| {
        [
            SchemaKind::Approval,
            SchemaKind::ApprovalResponse,
            SchemaKind::ApprovalConsumption,
        ]
        .map(|k| s.count_records(k).unwrap())
    })
    .unwrap()
    .unwrap()
}
#[test]
fn original_survives_lost_reply_and_revocation() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [r, a, d, c, ack, revoke] = packets(1);
    assert_eq!(recover(db, &r.approval, &pins()), Err(Denial::Missing));
    send(db, &r).unwrap();
    assert_eq!(send(db, &ack), Err(Denial::WrongContext));
    assert_eq!(
        admit(db, &raw(&a), &pins(), |_| Err(Denial::Stale)),
        Err(Denial::Stale)
    );
    assert_eq!(counts(db), [1, 0, 0]);
    let first = send(db, &a).unwrap();
    assert!(first.recovery.acknowledged.is_none());
    assert_eq!(send(db, &d), Err(Denial::Conflict));
    send(db, &revoke).unwrap();
    let replay = admit(db, &raw(&a), &pins(), |_| {
        panic!("historical replay requested authority")
    })
    .unwrap();
    assert!(replay.replay);
    assert_eq!(replay.original, first.original);
    assert_eq!(send(db, &c), Err(Denial::Stale));
    send(db, &ack).unwrap();
    let v = recover(db, &r.approval, &pins()).unwrap();
    assert_eq!(v.decision, Some(Approved));
    assert!(v.acknowledged.is_some());
    assert!(v.consumed.is_none());
    assert_eq!(counts(db), [1, 1, 0]);
}
#[test]
fn substitution_and_one_use() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [r, a, _, c, _, _] = packets(1);
    let q = proposal(1);
    send(db, &r).unwrap();
    let mut wrong = packets(2)[1].clone();
    wrong.approval = r.approval.clone();
    assert_eq!(send(db, &wrong), Err(Denial::Unauthenticated));
    assert_eq!(send(db, &packet(&q, wrong.fact)), Err(Denial::WrongContext));
    let mut bad = r.clone();
    bad.signatures.pop();
    assert_eq!(send(db, &bad), Err(Denial::Unauthenticated));
    send(db, &a).unwrap();
    for (attempt, action) in [
        (proposal(2).attempt, q.action.clone()),
        (q.attempt.clone(), h(222)),
    ] {
        let bad = packet(
            &q,
            Fact::Consume {
                answer: digest(&a).unwrap(),
                attempt,
                action,
            },
        );
        assert_eq!(send(db, &bad), Err(Denial::WrongContext));
    }
    assert!(!send(db, &c).unwrap().replay);
    assert!(send(db, &c).unwrap().replay);
    assert_eq!(counts(db), [1, 1, 1]);
}
#[test]
fn child() {
    let Ok(db) = std::env::var("PSYCHE_TEST_CHILD_DB") else {
        return;
    };
    let i = std::env::var("PSYCHE_TEST_INDEX").unwrap().parse().unwrap();
    let n: usize = std::env::var("PSYCHE_TEST_PACKET")
        .unwrap()
        .parse()
        .unwrap();

    #[cfg(feature = "test-fault-injection")]
    if let Ok(point) = std::env::var("PSYCHE_TEST_STAGE") {
        interrupted(
            Path::new(&db),
            &raw(&packets(i)[n]),
            &pins(),
            current,
            &point,
        )
        .unwrap();
        panic!("fault stage not reached")
    }
    if n == 5 {
        let views = discover(Path::new(&db), &pins(), |msg| {
            Ok(key(2).sign(msg).to_bytes().to_vec())
        })
        .unwrap();
        assert_eq!(views.len(), 3);
        assert!(
            views
                .iter()
                .all(|v| v.answer.is_some() && v.acknowledged.is_none() && v.consumed.is_none())
        );
        return;
    }
    match send(Path::new(&db), &packets(i)[n]) {
        Ok(o) => println!("result={}", if o.replay { "replay" } else { "first" }),
        Err(Denial::Conflict) => println!("result=conflict"),
        other => panic!("{other:?}"),
    }
}
fn race(db: &Path, jobs: &[(u8, u8)]) -> Vec<String> {
    let children: Vec<_> = jobs
        .iter()
        .map(|(i, n)| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "child", "--nocapture"])
                .env("PSYCHE_TEST_CHILD_DB", db)
                .env("PSYCHE_TEST_INDEX", i.to_string())
                .env("PSYCHE_TEST_PACKET", n.to_string())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    children
        .into_iter()
        .map(|child| {
            let out = child.wait_with_output().unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(out.status.success(), "{text}");
            text
        })
        .collect()
}
#[test]
fn cold_process_cohort() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for i in 1..=3 {
        send(db, &packets(i)[0]).unwrap();
    }
    let out = race(db, &[(1, 1), (2, 1), (3, 1), (1, 1), (2, 1), (3, 1)]);
    assert_eq!(out.iter().filter(|s| s.contains("result=first")).count(), 3);
    assert_eq!(
        out.iter().filter(|s| s.contains("result=replay")).count(),
        3
    );
    assert_eq!(
        discover(db, &pins(), |msg| Ok(key(3).sign(msg).to_bytes().to_vec())),
        Err(Denial::Unauthenticated)
    );
    race(db, &[(1, 5), (2, 5), (3, 5)]);
    send(db, &packets(2)[5]).unwrap();
    assert_eq!(send(db, &packets(2)[3]), Err(Denial::Stale));
    let out = race(db, &[(1, 3), (3, 3), (1, 3), (3, 3)]);
    assert_eq!(out.iter().filter(|s| s.contains("result=first")).count(), 2);
    assert_eq!(counts(db), [3, 3, 2]);
    send(db, &packets(4)[0]).unwrap();
    let out = race(db, &[(4, 1), (4, 2)]);
    assert_eq!(
        out.iter().filter(|s| s.contains("result=conflict")).count(),
        1
    );
    assert_eq!(counts(db), [4, 4, 2]);
    let views = discover(db, &pins(), |msg| Ok(key(2).sign(msg).to_bytes().to_vec())).unwrap();
    assert_eq!(views.len(), 4);
    for i in 1..=3 {
        let q = proposal(i);
        let v = views.iter().find(|v| v.proposal == q).unwrap();
        assert_eq!(v.revoked.is_some(), i == 2);
        assert_eq!(v.consumed.is_some(), i != 2);
        assert_eq!(v.answer, Some(digest(&packets(i)[1]).unwrap()));
    }
    println!("canonical requests=4 answers=4 uses=2 revoked=1 acknowledged=0");
}

#[test]
fn vectors() {
    let [r, a, d, c, ack, revoke] = packets(1);
    let mut altered = a.clone();
    altered.signatures[0][0] ^= 1;
    let mut unsupported = a.clone();
    unsupported.profile.push('2');
    let mut missing = r.clone();
    missing.signatures.pop();
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for p in [&r, &a, &c] {
        send(db, p).unwrap();
    }
    for p in [&altered, &missing] {
        assert_eq!(send(db, p), Err(Denial::Unauthenticated))
    }
    assert_eq!(send(db, &unsupported), Err(Denial::Unsupported));
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let obs: [serde_json::Value; 3] = ["approval", "approval_response", "approval_consumption"]
        .map(|k| {
            let b: Vec<u8> = conn
                .query_row(
                    "SELECT canonical_json FROM canonical_records WHERE kind=?",
                    [k],
                    |row| row.get(0),
                )
                .unwrap();
            serde_json::from_slice(&b).unwrap()
        });
    let vectors = serde_json::json!({
        "keys":(1..=5).map(|i|key(i).verifying_key().to_bytes()).collect::<Vec<_>>(),
        "packets":[r,a,d,c,ack,revoke],"invalid":[altered,unsupported,missing],"records":obs,
    });
    let data = canonical_bytes(&vectors).unwrap();
    if std::env::var("REGENERATE_OWNER_ANSWER").as_deref() == Ok("1") {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles/owner-answer/vectors.json");
        std::fs::write(&path, &data).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), data);
    } else {
        assert_eq!(
            include_bytes!("../../../profiles/owner-answer/vectors.json").as_slice(),
            data
        );
    }
}

#[test]
fn refusal_withdrawal_and_invalid_current_proof() {
    for decision in [Denied, Withdrawn] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let [r, _, _, _, _, _] = packets(1);
        let q = proposal(1);
        send(db, &r).unwrap();
        let a = packet(
            &q,
            Fact::Answer {
                request: digest(&r).unwrap(),
                owner: q.owner.clone(),
                decision,
            },
        );
        assert_eq!(
            admit(db, &raw(&a), &pins(), |_| current(b"stale")),
            Err(Denial::Unauthenticated)
        );
        send(db, &a).unwrap();
        let c = packet(
            &q,
            Fact::Consume {
                answer: digest(&a).unwrap(),
                attempt: q.attempt.clone(),
                action: q.action.clone(),
            },
        );
        assert_eq!(send(db, &c), Err(Denial::Stale));
        assert_eq!(counts(db), [1, 1, 0]);
    }
}

#[test]
fn generic_bypass_and_truncated_history() {
    use psyche_core::contracts::CanonicalDocument as Doc;
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [r, a, _, c, _, _] = packets(1);
    send(db, &r).unwrap();
    send(db, &a).unwrap();
    let v: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../profiles/owner-answer/vectors.json"
    ))
    .unwrap();
    let mut other = v["records"][1].clone();
    other["approval_response_id"] = serde_json::json!(id(RecordKind::ApprovalResponse, 4));
    let mut s = Store::open(db).unwrap();
    assert!(s.ingest(&canonical_bytes(&other).unwrap()).is_err());
    let Doc::ApprovalConsumption(mut wrong) =
        psyche_core::contracts::decode_document(&canonical_bytes(&v["records"][2]).unwrap())
            .unwrap()
    else {
        panic!()
    };
    wrong.attempt_id = proposal(2).attempt;
    assert!(s.admit_approval_consumption(&wrong).is_err());
    drop(s);
    send(db, &c).unwrap();
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.execute(
        "DELETE FROM audit_events WHERE sequence=(SELECT MAX(sequence) FROM audit_events)",
        [],
    )
    .unwrap();
    assert_eq!(recover(db, &r.approval, &pins()), Err(Denial::Corrupt));
    assert_eq!(send(db, &c), Err(Denial::Corrupt));
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn crash_matrix() {
    for n in [0, 1, 2, 3, 4, 5] {
        for stage in [
            "before_auth",
            "authenticated",
            "before_lock",
            "locked",
            "canonical",
            "evidence",
            "committed",
        ] {
            let root = tempfile::tempdir().unwrap();
            let db = &root.path().join("private/state");
            initialize(db, &pins()).unwrap();
            let ps = packets(1);
            if n > 0 {
                send(db, &ps[0]).unwrap();
            }
            if n >= 3 {
                send(db, &ps[1]).unwrap();
            }
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "child"])
                .env("PSYCHE_TEST_CHILD_DB", db)
                .env("PSYCHE_TEST_INDEX", "1")
                .env("PSYCHE_TEST_PACKET", n.to_string())
                .env("PSYCHE_TEST_STAGE", stage)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(86), "{n}/{stage}");
            let committed = stage == "committed";
            let state = recover(db, &ps[0].approval, &pins());
            if n == 0 && !committed {
                assert!(matches!(
                    state,
                    Err(Denial::Missing) | Err(Denial::Unavailable)
                ));
            } else {
                let v = state.unwrap();
                assert_eq!(
                    match n {
                        0 => Some(v.request),
                        1 | 2 => v.answer,
                        3 => v.consumed,
                        4 => v.acknowledged,
                        _ => v.revoked,
                    },
                    committed.then(|| digest(&ps[n]).unwrap())
                );
            }
            assert_eq!(send(db, &ps[n]).unwrap().replay, committed);
            assert_eq!(counts(db), [1, u64::from(n > 0), u64::from(n == 3)]);
        }
    }
}

#[test]
fn closed_profile_and_context_mutations() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [r, a, _, _, _, _] = packets(1);
    send(db, &r).unwrap();
    assert_eq!(
        Packet::decode(&vec![0; 8193], &pins()),
        Err(Denial::Malformed)
    );
    let mut junk = raw(&a);
    junk.push(b' ');
    assert_eq!(Packet::decode(&junk, &pins()), Err(Denial::Malformed));
    let mut collapsed = pins();
    collapsed.reviewer = collapsed.measurement;
    assert_eq!(
        Packet::decode(&raw(&r), &collapsed),
        Err(Denial::Unauthenticated)
    );
    let q = proposal(1);
    for name in [
        "objective",
        "intent",
        "graph",
        "lane",
        "initiator",
        "owner",
        "producer",
        "native_approval",
        "execution",
        "attempt",
        "action",
        "project",
        "revision",
        "measurement",
        "independent_review",
        "scope",
        "authority_revision",
        "expires",
    ] {
        let mut obj = serde_json::to_value(&q).unwrap();
        obj[name] = match name {
            "intent" | "graph" | "lane" | "attempt" => {
                serde_json::to_value(proposal(2)).unwrap()[name].clone()
            }
            "owner" | "initiator" | "producer" => serde_json::json!("principal:other"),
            "expires" => serde_json::json!(2_000_000_001),
            _ => serde_json::json!(h(234)),
        };
        let changed: Proposal = serde_json::from_value(obj).unwrap();
        let changed_request = packet(
            &changed,
            Fact::Request {
                proposal: Box::new(changed.clone()),
            },
        );
        let foreign = packet(
            &q,
            Fact::Answer {
                request: digest(&changed_request).unwrap(),
                owner: q.owner.clone(),
                decision: Approved,
            },
        );
        assert_eq!(send(db, &foreign), Err(Denial::WrongContext), "{name}");
    }
    let mut expired = proposal(2);
    expired.expires = 1_700_000_001;
    assert_eq!(
        send(
            db,
            &packet(
                &expired,
                Fact::Request {
                    proposal: Box::new(expired.clone())
                }
            )
        ),
        Err(Denial::Stale)
    );
    assert_eq!(counts(db), [1, 0, 0]);
}

#[test]
fn restore_keeps_one_use_and_cannot_infer_live_permission() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [r, a, _, c, _, _] = packets(1);
    send(db, &r).unwrap();
    send(db, &a).unwrap();
    let backup = db.with_file_name("before");
    let snapshot = |dest: &Path| {
        rusqlite::Connection::open(db)
            .unwrap()
            .execute("VACUUM INTO ?1", [dest.to_str().unwrap()])
            .unwrap();
    };
    snapshot(&backup);
    send(db, &c).unwrap();
    assert_eq!(
        admit(&backup, &raw(&c), &pins(), |_| Err(Denial::Stale)),
        Err(Denial::Stale)
    );
    assert_eq!(counts(&backup), [1, 1, 0]);
    let after = db.with_file_name("after");
    snapshot(&after);
    assert!(send(&after, &c).unwrap().replay);
    assert_eq!(counts(&after), [1, 1, 1]);
}

const EFFECT: &str = "psyche.experimental.owner-effect.v1";

fn host_proof(role: u8, stage: &str, prior: &Hash, evidence: Hash) -> Vec<u8> {
    let msg = canonical_bytes(&(EFFECT, stage, prior, &evidence)).unwrap();
    canonical_bytes(&effects::Proof {
        signature: key(role).sign(&msg).to_bytes().to_vec(),
        evidence,
    })
    .unwrap()
}

// The disposable fixture is the only host writer. Even this fixture may
// advance only after separate, current producer authorization.
#[test]
fn host_child() {
    use psyche_store::automation::{self, Association, HostEntry};
    let Ok(dir) = std::env::var("PSYCHE_EFFECT_TEST_HOME") else {
        return;
    };
    let dir = Path::new(&dir);
    let db = dir.join("owner");
    let point = std::env::var("PSYCHE_EFFECT_TEST_POINT").unwrap();
    let stop = |label: &str| {
        if label == point {
            std::process::exit(87)
        }
    };
    let [r, _, _, c, _, _] = packets(1);
    let host = key(6).verifying_key();
    let state = send(&db, &c).unwrap();
    if state.replay {
        effects::inspect(&db, dir, &r.approval, &pins(), &host).unwrap();
        return;
    }
    stop("consumed");
    let v = state.recovery;
    let q = &v.proposal;
    let (proof, _) = v.consumption_proof.unwrap();
    let packet = canonical_bytes(&(EFFECT, &v.request, &proof, &q.execution, &q.action)).unwrap();
    let binding = Association {
        producer: &q.producer,
        invocation: v.approval.as_str(),
        attempt: q.attempt.as_str(),
        packet: &packet,
        pin: host.as_bytes(),
    };
    let msg = canonical_bytes(&(
        EFFECT,
        "reserve",
        Hash::from_raw_bytes(&packet),
        host.to_bytes(),
    ))
    .unwrap();
    let permit = key(3).sign(&msg).to_bytes();
    let live = || {
        recover(&db, &r.approval, &pins())
            .unwrap()
            .revoked
            .is_none()
    };
    let res =
        automation::reserve(dir, &binding, &permit, |ms| ms / 1000 < q.expires && live()).unwrap();
    assert!(res.first);
    stop("reserved");
    let entry = HostEntry::enter(dir, &res.execution, &binding, live).unwrap();
    stop("entered");
    let marker = dir.join("single-marker");
    std::fs::File::create_new(marker)
        .unwrap()
        .sync_all()
        .unwrap();
    stop("applied");
    let reservation = digest(&(
        EFFECT,
        &res.execution,
        res.admitted_ms,
        Hash::from_raw_bytes(&packet),
        Hash::from_raw_bytes(&permit),
    ))
    .unwrap();
    let result = host_proof(6, "applied", &reservation, h(99));
    entry.finish(&result).unwrap();
    stop("receipt");
    let terminal = host_proof(3, "settled", &Hash::from_raw_bytes(&result), h(100));
    automation::retain(dir, &binding, &res.execution, &terminal).unwrap();
    stop("settled");
}

#[test]
fn interrupted_host_and_settlement() {
    use psyche_store::automation;
    for (i, point) in [
        "consumed", "reserved", "entered", "applied", "receipt", "settled",
    ]
    .iter()
    .enumerate()
    {
        let root = tempfile::tempdir().unwrap();
        let dir = &root.path().join("private");
        let db = &dir.join("owner");
        initialize(db, &pins()).unwrap();
        let [r, a, _, _, _, _] = packets(1);
        send(db, &r).unwrap();
        send(db, &a).unwrap();
        let spawn = || {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "host_child"])
                .env("PSYCHE_EFFECT_TEST_HOME", dir)
                .env("PSYCHE_EFFECT_TEST_POINT", point)
                .output()
                .unwrap()
        };
        let first = spawn();
        assert_eq!(first.status.code(), Some(87), "{point} {first:?}");
        for _ in 0..2 {
            assert!(spawn().status.success());
        }
        let view =
            effects::inspect(db, dir, &r.approval, &pins(), &key(6).verifying_key()).unwrap();
        assert_eq!(view.reservation.is_some(), i >= 1);
        assert_eq!(automation::host_count(dir).unwrap(), u64::from(i >= 2));
        assert_eq!(dir.join("single-marker").exists(), i >= 3);
        assert_eq!(view.application.is_some(), i >= 4);
        assert_eq!(view.verified_receipt.is_some(), i >= 4);
        assert_eq!(view.terminal_settlement.is_some(), i == 5);
        assert_eq!(counts(db), [1, 1, 1]);
        if i >= 1 {
            assert!(
                effects::inspect(db, dir, &r.approval, &pins(), &key(7).verifying_key()).is_err()
            );
        }
        if i == 5 {
            let conn = rusqlite::Connection::open(dir.join("automation.sqlite3")).unwrap();
            conn.execute("UPDATE terminals SET receipt=?", [b"invalid".as_slice()])
                .unwrap();
            assert!(
                effects::inspect(db, dir, &r.approval, &pins(), &key(6).verifying_key()).is_err()
            );
        }
    }
    println!("interruptions=6 reservations=5 entries=4 markers=3 receipts=2 settlements=1");
}

#[test]
fn delayed_revocation_preserves_prior_ack_or_use() {
    for n in [3, 4] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let ps = packets(1);
        let q = proposal(1);
        send(db, &ps[0]).unwrap();
        send(db, &ps[1]).unwrap();
        send(db, &dated(&q, ps[n].fact.clone(), ps[n].at + 2)).unwrap();
        let revoke = dated(&q, ps[5].fact.clone(), ps[5].at + 1);
        assert!(!send(db, &revoke).unwrap().replay);
        assert!(send(db, &revoke).unwrap().replay);
        let view = recover(db, &ps[0].approval, &pins()).unwrap();
        assert_eq!(view.revoked, Some(digest(&revoke).unwrap()));
        assert_eq!(view.consumed.is_some(), n == 3);
        assert_eq!(view.acknowledged.is_some(), n == 4);
        assert_eq!(
            send(db, &dated(&q, ps[3].fact.clone(), ps[3].at + 3)),
            Err(Denial::Stale)
        );
    }
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn early_packets_write_nothing_and_remain_deliverable() {
    use time::OffsetDateTime;
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    let at = |seconds| move || OffsetDateTime::from_unix_timestamp(seconds).unwrap();
    // The use precedes the revocation so that every kind is otherwise admissible.
    for i in [0, 1, 3, 5, 4] {
        let before = recover(db, &ps[0].approval, &pins());
        let early = test_clock(
            db,
            &raw(&ps[i]),
            &pins(),
            |_| panic!("an early packet requested fresh eligibility"),
            at(ps[i].at - 1),
        );
        assert_eq!(early, Err(Denial::NotYetValid), "packet {i}");
        assert_eq!(recover(db, &ps[0].approval, &pins()), before, "packet {i}");
        let due = test_clock(db, &raw(&ps[i]), &pins(), current, at(ps[i].at)).unwrap();
        assert!(!due.replay, "packet {i}");
    }
    assert_eq!(counts(db), [1, 1, 1]);
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn early_revocation_blocks_use_once_redelivered() {
    use time::OffsetDateTime;
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    let revoke = dated(&proposal(1), ps[5].fact.clone(), ps[5].at + 30);
    let deliver = |p: &Packet, now: i64| {
        let clock = || OffsetDateTime::from_unix_timestamp(now).unwrap();
        test_clock(db, &raw(p), &pins(), current, clock)
    };
    deliver(&ps[0], ps[0].at).unwrap();
    deliver(&ps[1], ps[1].at).unwrap();
    assert_eq!(deliver(&revoke, revoke.at - 1), Err(Denial::NotYetValid));
    // The same bytes, never a newly signed substitute.
    assert!(!deliver(&revoke, revoke.at).unwrap().replay);
    assert!(deliver(&revoke, revoke.at).unwrap().replay);
    assert_eq!(deliver(&ps[3], revoke.at), Err(Denial::Stale));
    assert_eq!(counts(db), [1, 1, 0]);
}

#[test]
fn revocation_refused_by_a_held_lock_is_recorded_on_redelivery() {
    for approve_use in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let ps = packets(1);
        send(db, &ps[0]).unwrap();
        send(db, &ps[1]).unwrap();
        let used = admit(db, &raw(&ps[3]), &pins(), |message| {
            // The pending use owns the writer lock past the busy timeout.
            let refused = std::thread::scope(|s| s.spawn(|| send(db, &ps[5])).join().unwrap());
            assert_eq!(refused, Err(Denial::Unavailable));
            if approve_use {
                current(message)
            } else {
                Err(Denial::Policy)
            }
        });
        assert_eq!(used.is_ok(), approve_use);
        let unrecorded = recover(db, &ps[0].approval, &pins()).unwrap();
        assert_eq!(unrecorded.revoked, None);
        assert!(!send(db, &ps[5]).unwrap().replay);
        assert!(send(db, &ps[5]).unwrap().replay);
        let view = recover(db, &ps[0].approval, &pins()).unwrap();
        assert_eq!(view.revoked, Some(digest(&ps[5]).unwrap()));
        assert_eq!(view.consumed.is_some(), approve_use);
        if !approve_use {
            assert_eq!(send(db, &ps[3]), Err(Denial::Stale));
        }
        assert_eq!(counts(db), [1, 1, u64::from(approve_use)]);
    }
}

#[test]
fn measurement_cannot_stand_in_for_independent_review() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let mut q = proposal(1);
    q.independent_review = q.measurement.clone();
    let request = packet(
        &q,
        Fact::Request {
            proposal: Box::new(q.clone()),
        },
    );
    assert_eq!(send(db, &request), Err(Denial::WrongContext));
    assert_eq!(counts(db), [0, 0, 0]);
}

#[test]
fn weak_keys_are_refused_in_every_role() {
    // The compressed identity point, a valid encoding of a small-order key.
    let mut identity = [0; 32];
    identity[0] = 1;
    let weak = ed25519_dalek::VerifyingKey::from_bytes(&identity).unwrap();
    assert!(weak.is_weak());
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    for role in 0..5 {
        let mut p = pins();
        *match role {
            0 => &mut p.identity,
            1 => &mut p.threads,
            2 => &mut p.coven,
            3 => &mut p.measurement,
            _ => &mut p.reviewer,
        } = weak;
        assert_eq!(initialize(db, &p), Err(Denial::Unauthenticated), "{role}");
        assert!(!db.exists());
        assert_eq!(
            Packet::decode(&raw(&packets(1)[0]), &p),
            Err(Denial::Unauthenticated),
            "{role}"
        );
    }
}

#[test]
fn discovery_capacity_is_atomic_and_replays_survive() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for i in 1..=32 {
        send(db, &packets(i)[0]).unwrap();
    }
    assert_eq!(send(db, &packets(33)[0]), Err(Denial::Unsupported));
    assert!(send(db, &packets(1)[0]).unwrap().replay);
    assert_eq!(
        discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec()))
            .unwrap()
            .len(),
        32
    );
    assert_eq!(counts(db), [32, 0, 0]);
}
#[test]
fn dedicated_store_only() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    let r = &packets(1)[0];
    assert_eq!(send(db, r), Err(Denial::Missing));
    assert!(!db.exists());
    drop(Store::open(db).unwrap());
    assert_eq!(send(db, r), Err(Denial::Unsupported));
    assert_eq!(initialize(db, &pins()), Err(Denial::Conflict));
    let adjunct = db.with_file_name("managed");
    initialize(&adjunct, &pins()).unwrap();
    assert_eq!(initialize(&adjunct, &pins()), Err(Denial::Conflict));
    let mut foreign = pins();
    foreign.reviewer = key(8).verifying_key();
    assert_eq!(
        admit(&adjunct, &raw(r), &foreign, current),
        Err(Denial::Unauthenticated)
    );
    let other = packets(2);
    let mut generic = Store::open(&adjunct).unwrap();
    let v: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../profiles/owner-answer/vectors.json"
    ))
    .unwrap();
    let error = generic
        .ingest(&canonical_bytes(&v["records"][0]).unwrap())
        .unwrap_err();
    assert_eq!(Denial::from(error), Denial::Policy);
    assert_eq!(counts(&adjunct), [0, 0, 0]);
    send(&adjunct, &other[0]).unwrap();
    assert_eq!(
        admit(&adjunct, &raw(&other[1]), &foreign, current),
        Err(Denial::Unsupported)
    );
}

#[test]
fn discovery_uses_one_snapshot_across_a_commit() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    send(db, &ps[0]).unwrap();
    let prior = discover(db, &pins(), |msg| {
        std::thread::scope(|s| {
            s.spawn(|| send(db, &ps[1])).join().unwrap().unwrap();
        });
        Ok(key(2).sign(msg).to_bytes().to_vec())
    })
    .unwrap();
    assert_eq!(prior.len(), 1);
    assert_eq!(prior[0].answer, None);
    assert_eq!(
        recover(db, &ps[0].approval, &pins()).unwrap().decision,
        Some(Approved)
    );
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn expires_while_signing_then_records_only_expired() {
    use time::OffsetDateTime;
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let q = proposal(1);
    let ps = packets(1);
    send(db, &ps[0]).unwrap();
    let now = std::cell::Cell::new(q.expires - 1);
    let clock = || OffsetDateTime::from_unix_timestamp(now.get()).unwrap();
    let result = test_clock(
        db,
        &raw(&ps[1]),
        &pins(),
        |msg| {
            now.set(q.expires);
            current(msg)
        },
        clock,
    );
    assert_eq!(result, Err(Denial::Stale));
    assert_eq!(counts(db), [1, 0, 0]);
    let expired = dated(
        &q,
        Fact::Answer {
            request: digest(&ps[0]).unwrap(),
            owner: q.owner.clone(),
            decision: Expired,
        },
        q.expires,
    );
    let outcome = test_clock(
        db,
        &raw(&expired),
        &pins(),
        |_| panic!("expiry never grants authority"),
        clock,
    )
    .unwrap();
    assert_eq!(outcome.recovery.decision, Some(Expired));
    assert!(
        test_clock(db, &raw(&expired), &pins(), |_| panic!(), clock)
            .unwrap()
            .replay
    );
    assert_eq!(
        recover(db, &ps[0].approval, &pins()).unwrap().decision,
        Some(Expired)
    );
    assert_eq!(counts(db), [1, 1, 0]);
}

#[test]
fn acknowledgement_tracks_the_answer_even_after_newer_host_events() {
    for later in [3, 5] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let q = proposal(1);
        let ps = packets(1);
        let t = ps[0].at;
        send(db, &ps[0]).unwrap();
        let response = dated(&q, ps[1].fact.clone(), t + 2);
        send(db, &response).unwrap();
        let answer = digest(&response).unwrap();
        let ack = Fact::Acknowledge {
            answer: answer.clone(),
        };
        let late = if later == 3 {
            Fact::Consume {
                answer,
                attempt: q.attempt.clone(),
                action: q.action.clone(),
            }
        } else {
            ps[5].fact.clone()
        };
        send(db, &dated(&q, late, t + 6)).unwrap();
        assert_eq!(send(db, &dated(&q, ack.clone(), t + 1)), Err(Denial::Stale));
        let delayed = dated(&q, ack, t + 3);
        assert!(!send(db, &delayed).unwrap().replay);
        assert!(send(db, &delayed).unwrap().replay);
        let view = recover(db, &ps[0].approval, &pins()).unwrap();
        assert_eq!(view.acknowledged, Some(digest(&delayed).unwrap()));
        assert_eq!(view.consumed.is_some(), later == 3);
        assert_eq!(view.revoked.is_some(), later == 5);
        assert!(view.authorized_actions.is_empty());
    }
}

#[test]
fn acknowledgement_cannot_advance_the_consumption_clock() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let q = proposal(1);
    let ps = packets(1);
    send(db, &ps[0]).unwrap();
    send(db, &ps[1]).unwrap();
    send(db, &dated(&q, ps[4].fact.clone(), ps[4].at + 10)).unwrap();
    let usage = dated(&q, ps[3].fact.clone(), ps[3].at + 5);
    assert!(!send(db, &usage).unwrap().replay);
    assert!(send(db, &usage).unwrap().replay);
    assert_eq!(counts(db), [1, 1, 1]);
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn wall_clock_regression_denies_new_authority_but_preserves_history() {
    use time::OffsetDateTime;
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    let now = std::cell::Cell::new(ps[0].at + 100);
    let clock = || OffsetDateTime::from_unix_timestamp(now.get()).unwrap();
    test_clock(db, &raw(&ps[0]), &pins(), current, clock).unwrap();
    assert_eq!(
        test_clock(
            db,
            &raw(&ps[1]),
            &pins(),
            |m| {
                now.set(now.get() - 1);
                current(m)
            },
            clock
        ),
        Err(Denial::Stale)
    );
    assert_eq!(
        test_clock(db, &raw(&ps[1]), &pins(), current, clock),
        Err(Denial::Stale)
    );
    assert!(
        test_clock(db, &raw(&ps[0]), &pins(), |_| panic!(), clock)
            .unwrap()
            .replay
    );
    now.set(ps[0].at + 101);
    test_clock(db, &raw(&ps[1]), &pins(), current, clock).unwrap();
    now.set(ps[0].at + 100);
    assert_eq!(
        test_clock(db, &raw(&ps[3]), &pins(), current, clock),
        Err(Denial::Stale)
    );
    test_clock(db, &raw(&ps[5]), &pins(), |_| panic!(), clock).unwrap();
    assert_eq!(counts(db), [1, 1, 0]);
}

#[test]
fn lost_receipts_of_revocation_or_ack_are_not_an_empty_history() {
    for n in [4, 5] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let ps = packets(1);
        for i in [0, 1, n] {
            send(db, &ps[i]).unwrap();
        }
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute(
            "DELETE FROM audit_events WHERE sequence=(SELECT MAX(sequence) FROM audit_events)",
            [],
        )
        .unwrap();
        drop(conn);
        assert_eq!(recover(db, &ps[0].approval, &pins()), Err(Denial::Corrupt));
        assert_eq!(
            discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())),
            Err(Denial::Corrupt)
        );
        assert_eq!(send(db, &ps[3]), Err(Denial::Corrupt));
        assert_eq!(counts(db), [1, 1, 0]);
    }
}

#[test]
fn empty_discovery_distinguishes_domains_from_incomplete_initialization() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let auth = |m: &[u8]| Ok(key(2).sign(m).to_bytes().to_vec());
    assert!(discover(db, &pins(), auth).unwrap().is_empty());
    let mut foreign = pins();
    foreign.owner = "other".into();
    assert_eq!(discover(db, &foreign, auth), Err(Denial::Unsupported));
    let incomplete = db.with_file_name("incomplete");
    drop(Store::open(&incomplete).unwrap());
    assert_eq!(
        discover(&incomplete, &pins(), auth),
        Err(Denial::Unsupported)
    );
}

#[test]
fn altered_audit_routing_and_metadata_are_not_storage_outages() {
    for change in [
        "correlation_id='foreign'",
        "event_code='unknown'",
        "public_details_json=zeroblob(12289)",
        "public_details_json=CAST(json_set(CAST(public_details_json AS TEXT),'$.nonce','bad') AS BLOB)",
        "created_at='1970-01-01T00:00:00Z'",
    ] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let ps = packets(1);
        for i in [0, 1, 5] {
            send(db, &ps[i]).unwrap();
        }
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute(
            &format!("UPDATE audit_events SET {change} WHERE sequence=4"),
            [],
        )
        .unwrap();
        drop(conn);
        assert_eq!(
            recover(db, &ps[0].approval, &pins()),
            Err(Denial::Corrupt),
            "{change}"
        );
        assert_eq!(send(db, &ps[3]), Err(Denial::Corrupt), "{change}");
        assert_eq!(counts(db), [1, 1, 0]);
    }
}

#[test]
fn unmarked_history_remains_read_only_under_the_original_keys() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    for i in [0, 1, 4, 5] {
        send(db, &ps[i]).unwrap();
    }
    let expected = recover(db, &ps[0].approval, &pins()).unwrap();
    // Recreate the predecessor's sequence starting with the signed request.
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.execute_batch("CREATE TEMP TABLE old AS SELECT * FROM audit_events WHERE sequence>1;
        DELETE FROM audit_events;
        DELETE FROM sqlite_sequence WHERE name='audit_events';
        INSERT INTO audit_events(event_code,correlation_id,public_details_json,created_at)
        SELECT event_code,correlation_id,public_details_json,created_at FROM old ORDER BY sequence;").unwrap();
    drop(conn);
    assert_eq!(recover(db, &ps[0].approval, &pins()).unwrap(), expected);
    assert_eq!(
        discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())).unwrap(),
        vec![expected]
    );
    let mut rotated = pins();
    rotated.reviewer = key(7).verifying_key();
    assert_eq!(
        recover(db, &ps[0].approval, &rotated),
        Err(Denial::Unauthenticated)
    );
    assert_eq!(send(db, &ps[1]), Err(Denial::Unsupported));
}

#[test]
fn invalid_trust_roots_do_not_create_or_claim_an_adjunct() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    let mut invalid = pins();
    invalid.reviewer = invalid.measurement;
    assert_eq!(initialize(db, &invalid), Err(Denial::Unauthenticated));
    assert!(!db.exists());
    let mut invalid = pins();
    invalid.producer.clone_from(&invalid.owner);
    assert_eq!(initialize(db, &invalid), Err(Denial::WrongContext));
    assert!(!db.exists());
    for name in ["".into(), "x".repeat(97), "user private".into()] {
        let mut invalid = pins();
        invalid.owner = name;
        assert_eq!(initialize(db, &invalid), Err(Denial::Malformed));
        assert!(!db.exists());
    }
    initialize(db, &pins()).unwrap();
}

#[test]
fn competing_initializers_cannot_cross_owner_domains() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    let barrier = &std::sync::Barrier::new(6);
    let results = std::thread::scope(|scope| {
        let racers: Vec<_> = (0..6)
            .map(|i| {
                scope.spawn(move || {
                    let mut p = pins();
                    p.owner = format!("owner:{i}");
                    barrier.wait();
                    let result = initialize(db, &p);
                    (p, result)
                })
            })
            .collect();
        racers
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|(_, r)| r.is_ok()).count(), 1);
    for (p, r) in results {
        let view = discover(db, &p, |m| Ok(key(2).sign(m).to_bytes().to_vec()));
        if r.is_ok() {
            assert_eq!(view, Ok(vec![]));
        } else {
            assert!(matches!(r, Err(Denial::Conflict | Denial::Unavailable)));
            assert_eq!(view, Err(Denial::Unsupported));
        }
    }
    assert_eq!(counts(db), [0, 0, 0]);
}

#[test]
fn signers_cannot_leave_a_pending_write_or_reuse_a_proof() {
    use std::sync::mpsc::sync_channel;
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    send(db, &ps[0]).unwrap();
    let (tx, rx) = sync_channel(1);
    let answer = |deadline| signer::admit(db, &raw(&ps[1]), &pins(), &tx, deadline);
    let future = || Instant::now() + Duration::from_secs(30);
    assert_eq!(answer(Instant::now()), Err(Denial::SignerTimeout));
    assert!(rx.try_recv().is_err());
    // Slow storage can spend a short budget before the challenge is queued.
    // Widen it until a timed-out call has really left one behind.
    let abandoned = [3, 10, 30]
        .into_iter()
        .find_map(|seconds| {
            let deadline = Instant::now() + Duration::from_secs(seconds);
            assert_eq!(answer(deadline), Err(Denial::SignerTimeout));
            rx.try_recv().ok()
        })
        .expect("a timed-out call queued its challenge");
    assert_eq!(counts(db), [1, 0, 0]);
    // A queued challenge is never retried or mistaken for the next call.
    tx.try_send(abandoned).unwrap();
    assert_eq!(answer(future()), Err(Denial::SignerUnavailable));
    let late = rx.try_recv().unwrap();
    let stale = [2, 3].map(|i| key(i).sign(&late.message).to_bytes());
    assert!(!late.respond(Ok(stale)));
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let next = || rx.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(next().respond(Ok(stale)));
            assert!(next().respond(Err(signer::Refusal::Stale)));
            assert!(next().respond(Err(signer::Refusal::Policy)));
            let fresh = next();
            let proofs = [2, 3].map(|i| key(i).sign(&fresh.message).to_bytes());
            assert!(fresh.respond(Ok(proofs)));
        });
        assert_eq!(answer(future()), Err(Denial::Unauthenticated));
        assert_eq!(answer(future()), Err(Denial::Stale));
        assert_eq!(answer(future()), Err(Denial::Policy));
        assert_eq!(counts(db), [1, 0, 0]);
        assert!(!answer(future()).unwrap().replay);
    });
    assert!(answer(Instant::now()).unwrap().replay);
    assert_eq!(
        signer::admit(db, &raw(&ps[3]), &pins(), &tx, future()),
        Err(Denial::SignerUnavailable)
    );
    for i in [4, 5] {
        signer::admit(db, &raw(&ps[i]), &pins(), &tx, Instant::now()).unwrap();
    }
    assert!(answer(Instant::now()).unwrap().recovery.revoked.is_some());
    assert_eq!(counts(db), [1, 1, 0]);
}

#[test]
fn bounded_discovery_never_reuses_a_session() {
    use std::sync::mpsc::sync_channel;
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let expected = send(db, &packets(1)[0]).unwrap().recovery;
    let (tx, rx) = sync_channel(1);
    let inspect = |deadline| signer::discover(db, &pins(), &tx, deadline);
    assert_eq!(inspect(Instant::now()), Err(Denial::SignerTimeout));
    let future = || Instant::now() + Duration::from_secs(10);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let next = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let challenge = next();
            let proof = key(2).sign(&challenge.message).to_bytes();
            assert!(challenge.respond(Ok([proof])));
            assert!(next().respond(Ok([proof])));
            drop(next());
        });
        assert_eq!(inspect(future()).unwrap(), vec![expected]);
        assert_eq!(inspect(future()), Err(Denial::Unauthenticated));
        assert_eq!(inspect(future()), Err(Denial::SignerUnavailable));
    });
    assert_eq!(inspect(future()), Err(Denial::SignerUnavailable));
}

#[test]
fn history_reader_child() {
    use explanation::Stage::*;
    let Some(db) = std::env::var_os("PSYCHE_OWNER_HISTORY_TEST_DB") else {
        return;
    };
    let db = Path::new(&db);
    let views = discover(db, &pins(), |msg| Ok(key(2).sign(msg).to_bytes().to_vec())).unwrap();
    assert_eq!(views.len(), 7);
    for view in views {
        let history = explanation::inspect(db, &view.approval, &pins()).unwrap();
        assert_eq!(history.profile, explanation::PROFILE);
        assert_eq!(history.decision, view);
        assert!(view.authorized_actions.is_empty());
        assert_eq!(view.effect, Unknown::Unknown);
        assert_eq!(view.receipt, Unknown::Unknown);
        assert_eq!(view.settlement, Unknown::Unknown);
        let stages: Vec<_> = history.events.iter().map(|e| e.stage).collect();
        let expected: &[_] = match (view.decision, view.revoked.is_some()) {
            (None, false) => &[Request],
            (None, true) => &[Request, Revocation],
            (Some(Approved), false) => &[Request, Answer],
            (Some(Approved), true) => &[Request, Answer, Consumption, Revocation, Acknowledgement],
            (Some(Denied), false) => &[Request, Answer, Acknowledgement],
            (Some(Withdrawn | Expired), false) => &[Request, Answer],
            _ => panic!("unexpected disposition"),
        };
        assert_eq!(stages, expected);
        assert!(
            history
                .events
                .windows(2)
                .all(|w| w[0].sequence < w[1].sequence)
        );
        let conn =
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        for e in &history.events {
            let raw: Vec<u8> = conn
                .query_row(
                    "SELECT public_details_json FROM audit_events WHERE sequence=?",
                    [e.sequence],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(e.evidence, Hash::from_raw_bytes(&raw));
            let evidence: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(e.packet, digest(&evidence["packet"]).unwrap());
            assert_eq!(e.signed_at, evidence["packet"]["at"].as_i64().unwrap());
            assert_eq!(e.sampled_at, evidence["committed"].as_i64().unwrap());
            let reference = match e.stage {
                Request => Some(&view.request),
                Answer => view.answer.as_ref(),
                Consumption => view.consumed.as_ref(),
                Acknowledgement => view.acknowledged.as_ref(),
                Revocation => view.revoked.as_ref(),
            };
            assert_eq!(reference, Some(&e.packet));
            // Reconstruct only from durable evidence. Even a future-dated
            // historical expiry must replay before consulting today's clock.
            let bytes = canonical_bytes(&evidence["packet"]).unwrap();
            let replay = admit(db, &bytes, &pins(), |_| {
                panic!("historical delivery requested fresh eligibility")
            })
            .unwrap();
            assert!(replay.replay);
            assert_eq!(replay.original, e.packet);
            assert_eq!(replay.recovery, view);
            assert_eq!(
                e.eligibility_checked_at_admission,
                matches!(e.stage, Request | Consumption)
                    || (e.stage == Answer && view.decision != Some(Expired))
            );
        }
        assert_eq!(
            explanation::inspect(db, &view.approval, &pins()).unwrap(),
            history
        );
        let text = serde_json::to_string(&history).unwrap();
        assert!(text.len() <= 8192);
        for private in ["signatures", "nonce", "current", "private_key"] {
            assert!(!text.contains(private));
        }
    }
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn fresh_reader_explains_each_disposition_without_client_state() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for i in 1..=7 {
        let ps = packets(i);
        let q = proposal(i);
        send(db, &ps[0]).unwrap();
        let answer = |decision| Fact::Answer {
            request: digest(&ps[0]).unwrap(),
            owner: q.owner.clone(),
            decision,
        };
        match i {
            1 => {}
            2 => {
                send(db, &ps[5]).unwrap();
            }
            3 => {
                send(db, &ps[1]).unwrap();
            }
            4 => {
                for j in [1, 3, 5, 4] {
                    send(db, &ps[j]).unwrap();
                }
            }
            5 => {
                send(db, &ps[2]).unwrap();
                send(
                    db,
                    &packet(
                        &q,
                        Fact::Acknowledge {
                            answer: digest(&ps[2]).unwrap(),
                        },
                    ),
                )
                .unwrap();
            }
            6 => {
                send(db, &packet(&q, answer(Withdrawn))).unwrap();
            }
            _ => {
                let expired = dated(&q, answer(Expired), q.expires);
                test_clock(
                    db,
                    &raw(&expired),
                    &pins(),
                    |_| panic!(),
                    || time::OffsetDateTime::from_unix_timestamp(q.expires).unwrap(),
                )
                .unwrap();
            }
        }
    }
    assert_eq!(counts(db), [7, 5, 1]);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "history_reader_child"])
        .env("PSYCHE_OWNER_HISTORY_TEST_DB", db)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    assert_eq!(counts(db), [7, 5, 1]);
}

#[test]
fn incompatible_schema_and_stored_contradiction_are_distinct_from_missing_authority() {
    for (sql,expected) in [
        ("PRAGMA user_version=9999",Denial::Unsupported),
        ("INSERT INTO audit_events(event_code,correlation_id,public_details_json,created_at)
          SELECT event_code,correlation_id,public_details_json,created_at FROM audit_events WHERE sequence=3",Denial::Corrupt),
    ]{
        let root=tempfile::tempdir().unwrap();
        let db=&root.path().join("private/state");
        initialize(db,&pins()).unwrap();
        let ps=packets(1);
        send(db,&ps[0]).unwrap();
        send(db,&ps[1]).unwrap();
        assert_eq!(send(db,&ps[2]),Err(Denial::Conflict));
        rusqlite::Connection::open(db).unwrap().execute_batch(sql).unwrap();
        assert_eq!(recover(db,&ps[0].approval,&pins()),Err(expected));
        assert_eq!(send(db,&ps[1]),Err(expected));
    }
}

#[test]
fn conflicting_reservation_cannot_be_reported_as_an_unavailable_store() {
    let root = tempfile::tempdir().unwrap();
    let dir = &root.path().join("private");
    let db = &dir.join("owner");
    initialize(db, &pins()).unwrap();
    let ps = packets(1);
    send(db, &ps[0]).unwrap();
    send(db, &ps[1]).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "host_child"])
        .env("PSYCHE_EFFECT_TEST_HOME", dir)
        .env("PSYCHE_EFFECT_TEST_POINT", "settled")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(87));
    let host = key(6).verifying_key();
    let inspect = || effects::inspect(db, dir, &ps[0].approval, &pins(), &host);
    assert!(inspect().unwrap().terminal_settlement.is_some());
    let ledger = rusqlite::Connection::open(dir.join("automation.sqlite3")).unwrap();
    let worker = rusqlite::Connection::open(dir.join("automation-host.sqlite3")).unwrap();
    for (store, table, field, bytes, expected) in [
        (&ledger, "reservations", "packet", 1, Denial::Conflict),
        (
            &ledger,
            "reservations",
            "permit",
            64,
            Denial::Unauthenticated,
        ),
        (&worker, "entries", "packet", 1, Denial::Conflict),
        (&worker, "results", "result", 1025, Denial::Malformed),
        (&ledger, "terminals", "receipt", 1025, Denial::Malformed),
    ] {
        let original: Vec<u8> = store
            .query_row(&format!("SELECT {field} FROM {table}"), [], |r| r.get(0))
            .unwrap();
        let update = format!("UPDATE {table} SET {field}=?");
        store.execute(&update, [vec![0u8; bytes]]).unwrap();
        assert_eq!(inspect(), Err(expected), "{table}.{field}");
        store.execute(&update, [original]).unwrap();
        assert!(inspect().unwrap().terminal_settlement.is_some());
    }
    worker.execute("DELETE FROM results", []).unwrap();
    assert_eq!(inspect(), Err(Denial::Corrupt));
    assert_eq!(counts(db), [1, 1, 1]);
}

#[test]
fn bounded_discovery_reports_size_and_preserves_capacity() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for i in 1..=32 {
        send(db, &packets(i)[0]).unwrap();
        if [1, 16, 32].contains(&i) {
            let started = std::time::Instant::now();
            let views = discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())).unwrap();
            let micros = started.elapsed().as_micros();
            let size = serde_json::to_vec(&views).unwrap().len();
            assert_eq!(views.len(), usize::from(i));
            assert!(views.iter().all(|v| v.authorized_actions.is_empty()));
            assert!(size <= usize::from(i) * 8192);
            println!("discovery requests={i} bytes={size} micros={micros}");
        }
    }
}

#[test]
fn final_slot_and_all_retained_decisions_survive_competing_writers() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    for i in 1..=31 {
        send(db, &packets(i)[0]).unwrap();
    }
    let barrier = &std::sync::Barrier::new(3);
    let proposals = std::thread::scope(|scope| {
        let write = |i| {
            barrier.wait();
            send(db, &packets(i)[0])
        };
        let left = scope.spawn(move || write(32));
        let right = scope.spawn(move || write(33));
        barrier.wait();
        let views = discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())).unwrap();
        assert!((31..=32).contains(&views.len()));
        assert!(views.iter().all(|v| v.answer.is_none()));
        [left.join().unwrap(), right.join().unwrap()]
    });
    let (winner, loser) = match proposals {
        [Ok(result), Err(Denial::Unsupported)] if !result.replay => (32, 33),
        [Err(Denial::Unsupported), Ok(result)] if !result.replay => (33, 32),
        other => panic!("expected exactly one final request, got {other:?}"),
    };
    assert_eq!(
        recover(db, &packets(loser)[0].approval, &pins()),
        Err(Denial::Missing)
    );
    for i in (1..=31).chain([winner]) {
        let ps = packets(i);
        for j in [1, 3, 5, 4] {
            assert!(!send(db, &ps[j]).unwrap().replay);
        }
    }
    assert_eq!(counts(db), [32, 32, 32]);
    assert_eq!(send(db, &packets(loser)[0]), Err(Denial::Unsupported));
    let started = std::time::Instant::now();
    let views = discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())).unwrap();
    let micros = started.elapsed().as_micros();
    assert_eq!(views.len(), 32);
    let size = serde_json::to_vec(&views).unwrap().len();
    assert!(size <= 32 * 8192);
    for v in &views {
        assert!(v.consumed.is_some() && v.revoked.is_some() && v.acknowledged.is_some());
        assert!(v.authorized_actions.is_empty());
    }
    for p in packets(winner) {
        let result = admit(db, &raw(&p), &pins(), |_| {
            panic!("replay cannot require fresh eligibility")
        });
        if matches!(
            p.fact,
            Fact::Answer {
                decision: Denied,
                ..
            }
        ) {
            assert_eq!(result, Err(Denial::Conflict));
        } else {
            assert!(result.unwrap().replay);
        }
    }
    let events: i64 = rusqlite::Connection::open(db)
        .unwrap()
        .query_row("SELECT count(*) FROM audit_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(events, 161);
    println!(
        "full requests=32 answers=32 uses=32 revoked=32 acknowledged=32 events={events} bytes={size} micros={micros}"
    );
}

#[path = "owner_decision/model.rs"]
mod model;

#[cfg(feature = "test-fault-injection")]
#[test]
fn initialization_child() {
    let Ok(db) = std::env::var("PSYCHE_OWNER_INIT_TEST_DB") else {
        return;
    };
    let stage = std::env::var("PSYCHE_OWNER_INIT_STAGE").unwrap();
    interrupted_initialize(Path::new(&db), &pins(), &stage).unwrap();
    panic!("initialization checkpoint not reached");
}

#[cfg(feature = "test-fault-injection")]
#[test]
fn interrupted_initialization_never_reclaims_an_existing_path() {
    for stage in ["created", "migrated", "marked", "initialized"] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "initialization_child"])
            .env("PSYCHE_OWNER_INIT_TEST_DB", db)
            .env("PSYCHE_OWNER_INIT_STAGE", stage)
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(88), "{stage}");
        let original = std::fs::read(db).unwrap();
        let mut rotated = pins();
        rotated.coven = key(8).verifying_key();
        assert_eq!(initialize(db, &rotated), Err(Denial::Conflict));
        assert_eq!(initialize(db, &pins()), Err(Denial::Conflict));
        assert_eq!(std::fs::read(db).unwrap(), original);
        let auth = |msg: &[u8]| Ok(key(2).sign(msg).to_bytes().to_vec());
        assert!(discover(db, &rotated, auth).is_err());
        let view = discover(db, &pins(), auth);
        if stage == "initialized" {
            assert_eq!(view, Ok(vec![]));
            assert!(!send(db, &packets(1)[0]).unwrap().replay);
            assert_eq!(counts(db), [1, 0, 0]);
        } else {
            assert!(view.is_err(), "{stage}");
            assert!(send(db, &packets(1)[0]).is_err());
            assert_eq!(std::fs::read(db).unwrap(), original);
        }
    }
}

#[test]
fn retained_snapshots_require_the_original_domain_and_an_independent_fence() {
    for advance in [3, 5] {
        let root = tempfile::tempdir().unwrap();
        let db = &root.path().join("private/state");
        initialize(db, &pins()).unwrap();
        let ps = packets(1);
        send(db, &ps[0]).unwrap();
        let original = send(db, &ps[1]).unwrap();
        let snapshot = db.with_file_name("restored");
        rusqlite::Connection::open(db)
            .unwrap()
            .execute("VACUUM INTO ?1", [snapshot.to_str().unwrap()])
            .unwrap();
        let mut proofs = None;
        admit(db, &raw(&ps[advance]), &pins(), |message| {
            let signed = current(message)?;
            proofs = Some(signed.clone());
            Ok(signed)
        })
        .unwrap();
        let historical = explanation::inspect(&snapshot, &ps[0].approval, &pins()).unwrap();
        assert_eq!(historical.decision, original.recovery);
        assert!(historical.decision.authorized_actions.is_empty());
        assert!(
            admit(&snapshot, &raw(&ps[1]), &pins(), |_| panic!())
                .unwrap()
                .replay
        );
        if let Some(old) = proofs {
            assert_eq!(
                admit(&snapshot, &raw(&ps[3]), &pins(), |_| Ok(old)),
                Err(Denial::Unauthenticated)
            );
        }
        // The original is a separate disposable stand-in for a producer's
        // authoritative fence. The restored file alone cannot make this check.
        let fenced = admit(&snapshot, &raw(&ps[3]), &pins(), |_| {
            let authoritative = recover(db, &ps[0].approval, &pins())?;
            assert_eq!(authoritative.request, historical.decision.request);
            assert!(authoritative.consumed.is_some() || authoritative.revoked.is_some());
            Err(Denial::Stale)
        });
        assert_eq!(fenced, Err(Denial::Stale));
        for role in 0..5 {
            let mut rotated = pins();
            let key_slot = match role {
                0 => &mut rotated.identity,
                1 => &mut rotated.threads,
                2 => &mut rotated.coven,
                3 => &mut rotated.measurement,
                _ => &mut rotated.reviewer,
            };
            *key_slot = key(7).verifying_key();
            assert_eq!(
                recover(&snapshot, &ps[0].approval, &rotated),
                Err(Denial::Unsupported)
            );
            let session = if role == 1 { 7 } else { 2 };
            assert_eq!(
                discover(&snapshot, &rotated, |m| Ok(key(session)
                    .sign(m)
                    .to_bytes()
                    .to_vec())),
                Err(Denial::Unsupported)
            );
        }
        assert_eq!(
            explanation::inspect(&snapshot, &ps[0].approval, &pins()).unwrap(),
            historical
        );
        assert_eq!(counts(&snapshot), [1, 1, 0]);
        assert_eq!(counts(db), [1, 1, u64::from(advance == 3)]);
    }
}

#[test]
fn discovery_never_hides_orphaned_canonical_rows() {
    let root = tempfile::tempdir().unwrap();
    let origin = &root.path().join("private/origin");
    initialize(origin, &pins()).unwrap();
    let ps = packets(2);
    for i in [0, 1, 3] {
        send(origin, &ps[i]).unwrap();
    }
    for kind in ["approval_response", "approval_consumption"] {
        let db = &origin.with_file_name(kind);
        initialize(db, &pins()).unwrap();
        let request = &packets(1)[0];
        send(db, request).unwrap();
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute("ATTACH DATABASE ? AS prior", [origin.to_str().unwrap()])
            .unwrap();
        assert_eq!(conn.execute("INSERT INTO main.canonical_records SELECT * FROM prior.canonical_records WHERE kind=?",[kind]).unwrap(),1);
        drop(conn);
        let result = discover(db, &pins(), |msg| Ok(key(2).sign(msg).to_bytes().to_vec()));
        assert_eq!(
            result.map(|views| views.len()),
            Err(Denial::Corrupt),
            "{kind}"
        );
        assert_eq!(send(db, &ps[0]), Err(Denial::Corrupt));
        assert_eq!(send(db, &packets(1)[1]), Err(Denial::Corrupt));
    }
}

#[test]
fn readers_see_only_commits_while_a_signer_abandons_admission() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let [request, answer, _, consume, _, _] = packets(1);
    send(db, &request).unwrap();
    let inspect = || explanation::inspect(db, &request.approval, &pins()).unwrap();
    for pending in [&answer, &consume] {
        let before = inspect();
        let result = admit(db, &raw(pending), &pins(), |_| {
            // The eligibility callback holds the writer lock. Independent
            // readers must still agree on the last fully committed prefix.
            std::thread::scope(|scope| {
                let details = scope.spawn(inspect);
                let discovery = scope
                    .spawn(|| discover(db, &pins(), |m| Ok(key(2).sign(m).to_bytes().to_vec())));
                let views = discovery.join().unwrap()?;
                assert_eq!(views.as_slice(), std::slice::from_ref(&before.decision));
                assert_eq!(details.join().unwrap(), before);
                Err(Denial::SignerUnavailable)
            })
        });
        assert_eq!(result, Err(Denial::SignerUnavailable));
        assert_eq!(inspect(), before);
        let committed = send(db, pending).unwrap();
        assert!(!committed.replay);
        assert_eq!(inspect().decision, committed.recovery);
    }
    assert_eq!(counts(db), [1, 1, 1]);
}

#[test]
fn signed_neighbor_references_cannot_acknowledge_revoke_or_consume() {
    let root = tempfile::tempdir().unwrap();
    let db = &root.path().join("private/state");
    initialize(db, &pins()).unwrap();
    let left = packets(1);
    let right = packets(2);
    for pair in [&left, &right] {
        send(db, &pair[0]).unwrap();
        send(db, &pair[1]).unwrap();
    }
    let histories =
        || [&left, &right].map(|ps| explanation::inspect(db, &ps[0].approval, &pins()).unwrap());
    let original = histories();
    let q = proposal(1);
    let foreign = digest(&right[1]).unwrap();
    for fact in [
        Fact::Acknowledge {
            answer: foreign.clone(),
        },
        Fact::Revoke {
            request: digest(&right[0]).unwrap(),
        },
        Fact::Consume {
            answer: foreign,
            attempt: q.attempt.clone(),
            action: q.action.clone(),
        },
    ] {
        let wrong = packet(&q, fact);
        assert_eq!(
            admit(db, &raw(&wrong), &pins(), |_| panic!()),
            Err(Denial::WrongContext)
        );
        assert_eq!(histories(), original);
    }
    for i in [3, 4, 5] {
        assert!(!send(db, &left[i]).unwrap().replay);
    }
    assert_eq!(histories()[1], original[1]);
    assert_eq!(counts(db), [2, 2, 1]);
}
