//! Agreement binding against the existing durable intent store.
#![allow(
    clippy::unwrap_used,
    reason = "controlled test records and temporary stores"
)]
use psyche_core::{
    contracts::{CanonicalDocument, IdentitySnapshot, Intent},
    digest::Sha256Digest,
    id::RecordId,
};
use psyche_runtime::finite::{
    Agreement, Control, EvidenceState, Response, Snapshot, Stop, Terms, fingerprint,
};
use psyche_store::Store;
use time::Duration;

fn embed(i: &mut Intent, t: &Terms) {
    i.constraints.insert(
        psyche_runtime::finite::CONSTRAINT.to_owned(),
        serde_json::to_value(t).unwrap(),
    );
}
fn pin(s: &str) -> Sha256Digest {
    Sha256Digest::from_raw_bytes(s.as_bytes())
}
fn intent(n: u32) -> Intent {
    let mut i: Intent = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.intent.v1.json"
    ))
    .unwrap();
    i.intent_id = RecordId::parse_any(&format!("int_{n:026}")).unwrap();
    i.principal_id = format!("owner-{}", n % 2);
    i.familiar_snapshot_id = RecordId::parse_any(&format!("ids_{n:026}")).unwrap();
    i.requested_outcome = "Local first run works without an account".to_owned();
    i
}
fn identity(i: &Intent) -> IdentitySnapshot {
    let mut snapshot: IdentitySnapshot = serde_json::from_str(include_str!(
        "../../psyche-core/tests/fixtures/vectors/psyche.identity_snapshot.v1.json"
    ))
    .unwrap();
    snapshot.snapshot_id = i.familiar_snapshot_id.clone();
    snapshot.principal_id = i.principal_id.clone();
    snapshot
}
fn retain_identity(store: &mut Store, i: &Intent) {
    store
        .insert(&CanonicalDocument::IdentitySnapshot(identity(i)))
        .unwrap();
}
fn terms(i: &Intent, response: Response) -> Terms {
    Terms {
        root: i.intent_id.clone(),
        revision: 1.try_into().unwrap(),
        previous: None,
        principal: pin(&format!("principal with audience: {}", i.principal_id)),
        familiar: pin(&format!("familiar binding: {}", i.familiar_snapshot_id)),
        criteria: pin("fixture criterion: first-run"),
        scope: pin("macOS/local"),
        triggers: pin("compatibility premise"),
        checker: pin("checker plus evidence v1"),
        freshness_seconds: 120.try_into().unwrap(),
        checks: 3.try_into().unwrap(),
        repairs: if response == Response::Observe { 0 } else { 1 },
        response,
        start: i.created_at,
        expiry: i.created_at + Duration::days(1),
    }
}

#[test]
fn owner_profile_is_explicit_and_correlated_before_acceptance() {
    use psyche_core::digest::digest;
    use psyche_runtime::finite::{DispatchIdentity, OwnerSubject, SUBJECT};
    use serde_json::json;
    let mut i = intent(202);
    let snapshot = identity(&i);
    let mut t = terms(&i, Response::Observe);
    embed(&mut i, &t);
    let legacy = fingerprint(&i, &t, &snapshot).unwrap();
    let owner = OwnerSubject {
        dispatch: DispatchIdentity {
            principal: i.principal_id.clone(),
            proof: "owner-grant:1".into(),
            audience: "psyche.automation.v1".into(),
            automation: "first-run".into(),
            revision: 1,
            definition: pin("definition"),
            root: snapshot.familiar_id.clone(),
            identity: "revision:1".into(),
            declaration: snapshot.declaration_digest.clone(),
            policy: "familiar-freshness:v1".into(),
            ceiling: 300,
        },
        generation: 1.try_into().unwrap(),
        bundle: pin("identity bundle"),
        restrictions: pin("owner restrictions"),
    };
    i.constraints.insert(SUBJECT.into(), json!(owner));
    assert!(fingerprint(&i, &t, &snapshot).is_err());
    t.familiar = owner.pin().unwrap();
    t.principal = digest(&(
        "psyche.automation.v1",
        json!({
            "authenticationState":"authenticated",
            "authorizationProofRef":"owner-grant:1",
            "principalId":i.principal_id
        }),
    ))
    .unwrap();
    embed(&mut i, &t);
    let key = fingerprint(&i, &t, &snapshot).unwrap();
    assert_ne!(key, legacy);
    for change in [
        |s: &mut DispatchIdentity| s.principal.push('x'),
        |s: &mut DispatchIdentity| s.proof.push('x'),
        |s: &mut DispatchIdentity| s.root.push('x'),
        |s: &mut DispatchIdentity| s.declaration = pin("other"),
        |s: &mut DispatchIdentity| s.audience.push('x'),
        |s: &mut DispatchIdentity| s.ceiling = 301,
    ] {
        let mut other = owner.clone();
        change(&mut other.dispatch);
        let mut altered = t.clone();
        altered.familiar = other.pin().unwrap();
        let mut request = i.clone();
        request.constraints.insert(SUBJECT.into(), json!(other));
        embed(&mut request, &altered);
        assert!(fingerprint(&request, &altered, &snapshot).is_err());
    }
    let mut malformed = json!(owner);
    malformed["extra"] = json!(true);
    i.constraints.insert(SUBJECT.into(), malformed);
    assert!(fingerprint(&i, &t, &snapshot).is_err());
    i.constraints.remove(SUBJECT);
    i.constraints
        .insert("psyche.finite-subject.v2".into(), json!(owner));
    assert!(fingerprint(&i, &t, &snapshot).is_err());
}

#[test]
fn concurrent_agreements_keep_distinct_limits_and_stop_conditions_on_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/psyche.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let mut records = vec![];
    for (n, response) in [
        (1, Response::Observe),
        (2, Response::Propose),
        (3, Response::RequestAuthorization),
    ] {
        let mut i = intent(n);
        let t = terms(&i, response);
        assert!(fingerprint(&i, &t, &identity(&i)).is_err());
        embed(&mut i, &t);
        let accepted = fingerprint(&i, &t, &identity(&i)).unwrap();
        store.insert(&CanonicalDocument::Intent(i.clone())).unwrap();
        retain_identity(&mut store, &i);
        records.push((i, t, accepted));
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    for (i, t, accepted) in &records {
        let a = Agreement::reopen(&store, &i.intent_id, accepted, None).unwrap();
        assert_eq!(a.intent(), i);
        assert_eq!(a.identity(), &identity(i));
        assert_eq!(a.key(), accepted);
        assert_eq!(a.remaining(None), Err(Stop::Blocked));
        let mut state = Snapshot {
            revision: a.key(),
            now: t.start - Duration::seconds(1),
            control: Control::Active,
            checks: 0,
            repairs: 0,
        };
        let remaining = |s: &Snapshot<'_>| a.remaining(Some(s));
        assert_eq!(remaining(&state), Err(Stop::Pending));
        state.now = t.start;
        assert_eq!(remaining(&state), Ok((3, t.repairs)));
        let regression = EvidenceState::RegressionObserved {
            evidence: pin("authenticated evidence"),
            remediation: pin("remediation"),
        };
        let eligible = a.eligibility(&regression, Some(&state)).unwrap();
        assert_eq!(eligible.checks_remaining, 3);
        assert_eq!(eligible.repairs_remaining, t.repairs);
        assert!(eligible.check);
        assert_eq!(eligible.response, Some(t.response));
        state.checks = 4;
        assert_eq!(remaining(&state), Err(Stop::Blocked));
        state.checks = 0;
        state.repairs = t.repairs + 1;
        assert_eq!(remaining(&state), Err(Stop::Blocked));
        state.repairs = 0;
        state.checks = 3;
        if t.repairs > 0 {
            assert_eq!(remaining(&state), Ok((0, 1)));
        }
        state.repairs = t.repairs;
        assert_eq!(remaining(&state), Err(Stop::BudgetExhausted));
        state.checks = 2;
        assert_eq!(remaining(&state), Ok((1, 0)));
        state.control = Control::Paused;
        assert_eq!(remaining(&state), Err(Stop::Paused));
        state.now = t.expiry;
        assert_eq!(remaining(&state), Err(Stop::Expired));
        state.control = Control::Revoked;
        assert_eq!(remaining(&state), Err(Stop::Revoked));
        let other_revision = pin("other");
        state.revision = &other_revision;
        assert_eq!(remaining(&state), Err(Stop::Superseded));
        let mut changed = t.clone();
        changed.expiry += Duration::seconds(1);
        assert!(fingerprint(i, &changed, &identity(i)).is_err());
        assert!(Agreement::reopen(&store, &i.intent_id, &pin("forged"), None).is_err());
        for (other, _, _) in &records {
            if other.intent_id != i.intent_id {
                assert!(Agreement::reopen(&store, &other.intent_id, accepted, None).is_err());
            }
        }
    }
    assert_eq!(store.total_record_count().unwrap(), 6);
}

#[test]
fn replacing_terms_requires_a_new_intent_acceptance_and_the_exact_predecessor() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("private/psyche.sqlite3")).unwrap();
    let mut first = intent(1);
    let mut next = intent(3);
    next.created_at += Duration::seconds(1);

    let mut t = terms(&first, Response::Propose);
    retain_identity(&mut store, &first);
    embed(&mut first, &t);
    store
        .insert(&CanonicalDocument::Intent(first.clone()))
        .unwrap();
    let key = fingerprint(&first, &t, &identity(&first)).unwrap();
    let a = Agreement::reopen(&store, &first.intent_id, &key, None).unwrap();
    t.previous = Some(key.clone());
    t.start = next.created_at;
    t.revision = 2.try_into().unwrap();
    t.criteria = pin("changed");
    retain_identity(&mut store, &next);
    embed(&mut next, &t);
    store
        .insert(&CanonicalDocument::Intent(next.clone()))
        .unwrap();
    let replacement = fingerprint(&next, &t, &identity(&next)).unwrap();
    assert!(Agreement::reopen(&store, &next.intent_id, &key, Some(&a)).is_err());
    assert!(Agreement::reopen(&store, &next.intent_id, &replacement, None).is_err());
    let b = Agreement::reopen(&store, &next.intent_id, &replacement, Some(&a)).unwrap();
    assert_ne!(b.key(), a.key());
    t.previous = Some(pin("wrong predecessor"));
    let mut wrong_intent = intent(5);
    wrong_intent.created_at = next.created_at;
    retain_identity(&mut store, &wrong_intent);
    embed(&mut wrong_intent, &t);
    store
        .insert(&CanonicalDocument::Intent(wrong_intent.clone()))
        .unwrap();
    let wrong = fingerprint(&wrong_intent, &t, &identity(&wrong_intent)).unwrap();
    assert!(Agreement::reopen(&store, &wrong_intent.intent_id, &wrong, Some(&a)).is_err());
}

#[test]
fn constraint_requires_an_exact_named_object_and_explicit_predecessor() {
    use psyche_runtime::finite::CONSTRAINT;
    use serde_json::json;
    let mut i = intent(1);
    let t = terms(&i, Response::Propose);
    let v = serde_json::to_value(&t).unwrap();
    let positional = json!([
        v["root"],
        v["revision"],
        v["previous"],
        v["principal"],
        v["familiar"],
        v["criteria"],
        v["scope"],
        v["triggers"],
        v["checker"],
        v["freshness_seconds"],
        v["checks"],
        v["repairs"],
        v["response"],
        v["start"],
        v["expiry"]
    ]);
    let mut other = v.clone();
    other["response"] = json!({"Propose":null});
    let mut missing = v.clone();
    missing.as_object_mut().unwrap().remove("previous");
    let mut extra = v.clone();
    extra["renew"] = json!(true);
    for malformed in [positional, other, missing, extra] {
        i.constraints.insert(CONSTRAINT.to_owned(), malformed);
        assert!(fingerprint(&i, &t, &identity(&i)).is_err());
    }
}

#[test]
fn missing_familiar_snapshot_cannot_establish_the_agreement() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("private/psyche.sqlite3")).unwrap();
    let mut i = intent(1);
    let t = terms(&i, Response::Propose);
    embed(&mut i, &t);
    let accepted = fingerprint(&i, &t, &identity(&i)).unwrap();
    store.insert(&CanonicalDocument::Intent(i.clone())).unwrap();
    assert!(Agreement::reopen(&store, &i.intent_id, &accepted, None).is_err());
}

#[test]
fn restored_snapshot_with_the_same_id_must_match_the_accepted_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("private/psyche.sqlite3")).unwrap();
    let mut i = intent(2);
    let t = terms(&i, Response::Observe);
    embed(&mut i, &t);
    let accepted = fingerprint(&i, &t, &identity(&i)).unwrap();
    store.insert(&CanonicalDocument::Intent(i.clone())).unwrap();
    let mut changed = identity(&i);
    changed.role_skill_digest = pin("different restrictions");
    assert_ne!(fingerprint(&i, &t, &changed).unwrap(), accepted);
    store
        .insert(&CanonicalDocument::IdentitySnapshot(changed))
        .unwrap();
    assert!(Agreement::reopen(&store, &i.intent_id, &accepted, None).is_err());
    let mut foreign = identity(&i);
    foreign.principal_id = "other".to_owned();
    let mut future = identity(&i);
    future.resolved_at = i.created_at + Duration::seconds(1);
    for invalid in [foreign, future, identity(&intent(4))] {
        assert!(fingerprint(&i, &t, &invalid).is_err());
    }
}
