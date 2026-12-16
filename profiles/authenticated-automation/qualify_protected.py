"""Qualify the owner-local proposal and protected-step profile on installed binaries."""

import argparse
import copy
from contextlib import closing
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
import time

import qualify_installed as fixture
import qualify_pair as pair

PROFILE = "coven.psyche.protected-step.v1"
EXTENSION = "psyche.automation.protected-step.v1"


def report(case, **observations):
    print(json.dumps({"case": case, **observations}, sort_keys=True), flush=True)


def read_db(path):
    return sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)


def readonly_count(db, table):
    # All table names in this verifier are code constants.
    exists = db.execute("SELECT 1 FROM sqlite_schema WHERE name=? AND type='table'", (table,)).fetchone()
    return db.execute("SELECT count(*) FROM " + table).fetchone()[0] if exists else 0


def evidence_counts(home):
    with closing(read_db(home.home / "coven.sqlite3")) as db:
        decisions = readonly_count(db, "automation_threads_decisions")
        consumed = 0
        if readonly_count(db, "automation_threads_store_events"):
            consumed = db.execute(
                "SELECT count(*) FROM automation_threads_store_events WHERE kind='consumption'"
            ).fetchone()[0]
        attempts = readonly_count(db, "automation_attempts")
        bindings = readonly_count(db, "automation_psyche_invocations_v1")
    counts = {"attempts": attempts, "bindings": bindings, "decisions": decisions, "threadsConsumptions": consumed,
              "workers": home.operator("pair-host-count")["counts"]}
    ledger = home.data / "automation-protected-step.sqlite3"
    if ledger.exists():
        with closing(read_db(ledger)) as db:
            for label, schema in (("consumptions", "approval_consumption"), ("requests", "approval")):
                counts[label] = db.execute("SELECT count(*) FROM canonical_records WHERE schema_version=?",
                                           (f"psyche.{schema}.v1",)).fetchone()[0]
            counts["markers"] = db.execute("SELECT count(*) FROM audit_events WHERE event_code='protected_fixture_append'").fetchone()[0]
    else:
        counts.update(markers=0, consumptions=0, requests=0)
    return counts


def register(home, original, name, proposal_safe, parent_key=None, *, profile=PROFILE):
    definition = copy.deepcopy(original)
    definition["id"] = name
    with closing(read_db(home.home / "coven.sqlite3")) as db:
        (principal,), = db.execute("SELECT principal_id FROM automation_owner_principal").fetchall()
    authority = definition["authority"]
    authority.update(
        actionType="state.migrate", riskClass="R3", capabilities=["state.mutate"], proposalSafe=proposal_safe,
        scopes=[{"kind": "evidence", "principal_id": principal, "automation_id": name,
                 "retention_classes": ["authority_evidence_90d"]}],
        psycheRequest={"profile": profile, "operation": "record-fixture-marker"},
    )
    if parent_key is not None:
        authority["psycheRequest"]["parentAdoptionKey"] = parent_key
    home.action({"action": "coven.automations.definition.create.v1", "definition": definition,
                 "adoptionKey": "register:" + name})


def owner_command(verb, **fields):
    return {"action": f"coven.automations.psyche.protected.{verb}.v1", "profile": PROFILE, **fields}


def operator(home, verb, packet, expected=0):
    path = home.root / "protected-packet.json"
    fixture.write_private(path, json.dumps(packet))
    return home.operator(verb, "--packet", path, expected=expected)


def stored_digests(home):
    files = [home.home / "coven.sqlite3", *sorted(home.data.glob("*.sqlite3"))]
    digests = {}
    for path in files:
        with closing(read_db(path)) as db:
            # SQLite backup makes committed WAL pages visible and leaves the source read-only.
            with closing(sqlite3.connect(":memory:")) as snapshot:
                db.backup(snapshot)
                h = hashlib.sha256()
                for statement in snapshot.iterdump():
                    h.update(statement.encode())
                    h.update(b"\n")
                digests[path.name] = h.hexdigest()
    return digests


def check_commitments(home, graph, *packets):
    with closing(read_db(home.data / "automation.sqlite3")) as db:
        version, = db.execute("PRAGMA user_version").fetchone()
        observed = db.execute("SELECT phase,digest FROM protected_commitments WHERE execution=? ORDER BY phase",
                              (graph["graphId"],)).fetchall()
    assert version == 2
    assert observed == [(i, pair.digest_json(p)) for i, p in enumerate(packets, start=1)]


def qualify_restored_pair(home, root, workers, receipt):
    receipt_path = root / "paired-receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    for snapshot in ("complete", "missing", "pending"):
        dest = root / ("restored-" + snapshot)
        dest.mkdir(mode=0o700)
        for database in sorted(home.data.glob("*.sqlite3")):
            source_path = database
            if database.name == "automation-protected-step.sqlite3":
                if snapshot == "missing":
                    continue
                if snapshot == "pending":
                    source_path = home.root / "pending-history.sqlite3"
            with closing(read_db(source_path)) as source, closing(sqlite3.connect(dest / database.name)) as target:
                source.backup(target)
            (dest / database.name).chmod(0o600)
        config = root / (dest.name + ".toml")
        pair.write_config(home, config, dest, workers, False)
        fixture.write_private(config, config.read_text() + f'\n[extensions."{EXTENSION}"]\nenabled = true\n')
        if snapshot == "complete":
            observed = home.operator("verify", "--receipt", receipt_path, config=config)
            assert observed["status"] == "verified" and observed["receiptId"] == receipt["baseReceipt"]["receiptId"]
            assert home.operator("protected-count", config=config)["count"] == 1
        else:
            observed = home.operator("verify", "--receipt", receipt_path, config=config, expected=5)
            assert observed["status"] == "storage_unavailable"
            assert (dest / "automation-protected-step.sqlite3").exists() == (snapshot == "pending")
        assert home.operator("pair-host-count", config=config)["counts"] == [1, 1]
        report("restored-protected-pair", snapshot=snapshot, status=observed["status"],
               originalReceipt=receipt["baseReceipt"]["receiptId"], workerEntries=[1, 1])


def check_current_copy(home, previous_coven, expected):
    """A pre-opt-in snapshot still has the current issuer's ward schema."""
    assert not home.sock.exists()
    assert "coven.sqlite3" in expected and stored_digests(home) == expected
    refused = subprocess.run([previous_coven, "daemon", "serve"], env=home.env, cwd=home.root,
                             capture_output=True, timeout=15, check=False)
    reason = "unsupported ward_audit schema fingerprint"
    assert refused.returncode == 1 and not refused.stdout and refused.stderr == f"Error: {reason}\n".encode()
    assert stored_digests(home) == expected
    return reason


def matched_history(previous_coven, previous_psyche):
    """Create the positive control with the same pair that will read it."""
    with tempfile.TemporaryDirectory(prefix="p-old-", dir="/tmp") as directory:
        old = fixture.Home(Path(directory).resolve(), previous_coven, previous_psyche)
        old.setup()
        with old.running():
            old.provision()
            result = old.action(old.dispatch)["result"]
            receipt = old.action(fixture.command("settle", adoptionKey=fixture.KEY, result=result))
            path = old.root / "receipt.json"
            fixture.write_private(path, json.dumps(receipt))
            verified = old.operator("verify", "--receipt", path)
            assert verified["status"] == "verified" and old.count() == 1
        stores = stored_digests(old)
        fixture.write_config(old.cfg, old.data, old.sock, old.public_pin, allow_fresh=False)
        assert stored_digests(old) == stores
        with old.running():
            assert old.action(old.lookup)["receipt"] == receipt
            assert old.action(old.dispatch)["result"] == result
            assert old.operator("verify", "--receipt", path) == verified and old.count() == 1
        return {"issuer": fixture.digest(previous_coven), "consumer": fixture.digest(previous_psyche),
                "stores": stores, "receipt": verified["receiptId"], "hostEntries": 1}


def check_digest_rollback(coven, psyche, previous_coven, previous_psyche, workers, *, parent="/tmp"):
    with tempfile.TemporaryDirectory(prefix="psyche-rollback-", dir=parent) as directory:
        root = Path(directory).resolve()
        live_path, restored_path = root / "live", root / "restored"
        live_path.mkdir(mode=0o700)
        home = fixture.Home(live_path, coven, psyche)
        home.setup()
        with home.running():
            baseline = home.provision()
            result = home.action(home.dispatch)["result"]
            receipt = home.action(fixture.command("settle", adoptionKey=fixture.KEY, result=result))
            receipt_path = live_path / "receipt.json"
            fixture.write_private(receipt_path, json.dumps(receipt))
            verified = home.operator("verify", "--receipt", receipt_path)
            assert verified["status"] == "verified" and home.count() == 1
        pre_opt_in = stored_digests(home)
        restored_path.mkdir(mode=0o700)
        restored = fixture.Home(restored_path, previous_coven, previous_psyche)
        shutil.copytree(live_path, restored_path, dirs_exist_ok=True)
        with home.running():
            configure(home, workers, True, True)
            check_protected(home, baseline, workers, lose_approval_ack=True)
            assert home.action(home.lookup)["receipt"] == receipt
            assert home.operator("verify", "--receipt", receipt_path) == verified and home.count() == 1
            before = evidence_counts(home)
            paired_receipt = home.action(pair.command("reconcile", adoptionKey=pair.KEY))["receipt"]
            with closing(read_db(home.data / "automation-protected-step.sqlite3")) as db:
                raw, = db.execute("SELECT public_details_json FROM audit_events WHERE event_code='protected_step_pending'").fetchone()
                pending = json.loads(raw)
            configure(home, workers, False, True)
            protected = operator(home, "protected-lookup", pending)
            assert protected["status"] == "applied"
        qualify_restored_pair(home, root, workers, paired_receipt)
        original_digest = stored_digests(home)
        # The former issuer opens the actual stopped upgraded store. Its startup must explicitly identify the generation.
        refused = subprocess.run([previous_coven, "daemon", "serve"], env=home.env, cwd=home.root,
                                 capture_output=True, timeout=15, check=False)
        assert refused.returncode != 0 and b"unsupported Psyche bridge schema fingerprint" in refused.stderr
        previous_config = root / "previous-reader.toml"
        fixture.write_config(previous_config, home.data, home.sock, home.public_pin, allow_fresh=False)
        old_consumer = restored.operator("verify", "--receipt", receipt_path, config=previous_config, expected=5)
        assert old_consumer == {"status": "storage_unavailable"}
        assert stored_digests(home) == original_digest
        assert evidence_counts(home) == before
        refusal = check_current_copy(restored, previous_coven, pre_opt_in)
        historical = matched_history(previous_coven, previous_psyche)
        with home.running():
            assert home.action(home.lookup)["receipt"] == receipt
            assert home.operator("verify", "--receipt", receipt_path) == verified and home.count() == 1
            assert operator(home, "protected-lookup", pending) == protected
            assert home.operator("protected-count") == {"status": "observed", "profile": PROFILE,
                                                       "count": 1, "freshAdmission": False}
            assert evidence_counts(home) == before
        return {"receipt": verified["receiptId"], "hostEntries": 1, "freshAdmission": False,
                "olderIssuerRefusal": "unsupported Psyche bridge schema fingerprint", "upgradeRestored": before,
                "preservedStoreDigests": original_digest, "preOptInStores": pre_opt_in,
                "preOptInRefusal": refusal, "matchedHistory": historical}


def original_graph(home, original):
    """Capture original Coven invocation and both real Psyche assignments before proposing a step."""
    definition = copy.deepcopy(original)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = {
        "profile": pair.PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
    }
    home.action({"action": "coven.automations.definition.create.v1",
                 "adoptionKey": "register:pair", "definition": definition})
    dispatch = pair.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    accepted = home.action(dispatch)
    result = accepted["result"]
    retained = home.action(pair.command("reconcile", adoptionKey=pair.KEY))
    assert retained["disposition"] == "result_available" and retained["receipt"] is None
    with closing(read_db(home.home / "coven.sqlite3")) as db:
        attempt, packet = db.execute(
            "SELECT attempt_id,packet FROM automation_psyche_invocations_v1 WHERE adoption_key=?", (pair.KEY,)
        ).fetchone()
        assert db.execute("SELECT count(*) FROM automation_psyche_results_v1 WHERE adoption_key=?",
                          (pair.KEY,)).fetchone()[0] == 0
    assert json.loads(packet) == accepted["packet"] and retained["result"] == result
    pair.verify_assignments(home, json.loads(packet), result)
    with closing(read_db(home.data / "automation-pair-host.sqlite3")) as db:
        lane_attempt, observation, work = db.execute(
            "SELECT c.attempt,e.observation,r.result FROM claims c JOIN entries e USING(execution,role) "
            "JOIN results r USING(execution,role) WHERE c.execution=? AND c.role='verifier'", (result["executionId"],)
        ).fetchone()
    assert lane_attempt == attempt
    assert pair.digest_json(json.loads(observation)) == json.loads(work)["entryDigest"]
    return {"attemptId": attempt, "graphId": result["executionId"],
            "invocationId": json.loads(packet)["invocation"]["invocationKey"],
            "laneId": json.loads(work)["assignmentDigest"]}, result


def configure(home, workers, allow_fresh, protected):
    pair.write_config(home, home.cfg, home.data, workers, allow_fresh)
    if protected:
        fixture.write_private(home.cfg, home.cfg.read_text() + f'\n[extensions."{EXTENSION}"]\nenabled = true\n')


def executable_authority(home):
    with closing(read_db(home.home / "coven.sqlite3")) as db:
        bindings = []
        if readonly_count(db, "familiar_bindings"):
            bindings = list(db.execute("SELECT binding_id,binding_digest,purpose,target_type,target_id FROM familiar_bindings "
                                   "ORDER BY binding_id"))
        grants = list(db.execute("SELECT automation_id,revision,command,adoption_key,request_digest,authority,principal_id "
                                 "FROM automation_owner_grants ORDER BY automation_id,revision,command,adoption_key"))
    return bindings, grants


def check_proposal(home, baseline):
    key = "propose:marker:one"
    register(home, baseline, "proposal", True)
    before = evidence_counts(home)
    dispatch_bindings, grants = executable_authority(home)
    assert not dispatch_bindings
    request = owner_command("prepare", adoptionKey=key, expectedRevision=1, automationId="proposal")
    response = home.action(request)
    assert set(response) == {"status", "proposal"} and response["status"] == "proposal_only"
    proposal = response["proposal"]
    assert proposal["protected_effects_performed"] is False and proposal["requires_new_adoption"] is True
    assert proposal["result_claim"] == "proposal_only" and proposal["status"] == "not_executed"
    with closing(read_db(home.home / "coven.sqlite3")) as db:
        row = db.execute("SELECT outcome,request_digest,decision_digest FROM automation_threads_decisions "
                         "WHERE adoption_key=?", (key,)).fetchone()
        assert row == ("degrade_to_proposal", proposal["request_digest"], proposal["content_digest"])
    assert executable_authority(home) == (dispatch_bindings, grants), "proposal changed executable authority"
    counts = evidence_counts(home)
    expected = dict(before, decisions=before["decisions"] + 1)
    assert counts == expected and counts["workers"] == [0, 0]
    assert all(counts[name] == 0 for name in ("bindings", "attempts", "markers", "consumptions", "threadsConsumptions"))
    home.daemon("restart")
    assert home.action(owner_command("lookup", adoptionKey=key)) == response
    assert home.action(request) == response and evidence_counts(home) == expected
    assert executable_authority(home) == (dispatch_bindings, grants)
    report("7-degrade-to-proposal", proposal=proposal["proposal_id"], before=before, afterRestart=counts,
           dispatchPurposeBindings=len(dispatch_bindings), unchangedOwnerGrantCount=len(grants), totalFamiliarBindings=len(dispatch_bindings))


def read_records(db, schema):
    return [json.loads(row[0]) for row in db.execute(
        "SELECT canonical_json FROM canonical_records WHERE schema_version=?", (f"psyche.{schema}.v1",)
    )]


def ledger_witness(home, packet, applied):
    with closing(read_db(home.data / "automation-protected-step.sqlite3")) as db:
        audit = {code: json.loads(raw) for code, raw in db.execute(
            "SELECT event_code,public_details_json FROM audit_events WHERE correlation_id=?", (packet["graphId"],)
        )}
        assert audit["protected_step_pending"]["attemptId"] == packet["attemptId"]
        assert audit["protected_step_pending"]["laneId"] == packet["laneId"]
        assert audit["protected_step_pending"]["invocationId"] == packet["invocationId"]
        graph, = read_records(db, "graph")
        node, = read_records(db, "graph_node")
        approval, = read_records(db, "approval")
        assert approval["node_id"] == node["node_id"] and node["graph_id"] == graph["graph_id"]
        def state(identifier):
            return db.execute("SELECT to_state FROM transitions WHERE record_id=? ORDER BY sequence DESC LIMIT 1",
                              (identifier,)).fetchone()[0]
        assert state(graph["graph_id"]) == ("running" if applied else "waiting_approval")
        assert state(node["node_id"]) == ("ready" if applied else "blocked")
        if applied:
            assert audit["protected_step_applied"] == packet
            consumption, = read_records(db, "approval_consumption")
            response, = read_records(db, "approval_response")
            marker, = read_records(db, "evidence")
            assert consumption["approval_response_id"] == response["approval_response_id"]
            assert consumption["approval_id"] == response["approval_id"] == approval["approval_id"]
            assert response["scope_digest"] == "sha256:" + packet["scopeDigest"]
            assert consumption["consumed_action_digest"] == "sha256:" + packet["requestDigest"]
            assert consumption["attempt_id"] == marker["attempt_id"] and marker["node_id"] == node["node_id"]
            raw = db.execute("SELECT correlation_id,public_details_json FROM audit_events "
                             "WHERE event_code='protected_fixture_append'").fetchall()
            assert raw == [(marker["evidence_id"], b"psyche protected fixture marker v1")]
            assert marker["collection_method"] == "protected_fixture_append"
            assert marker["content_digest"] == "sha256:" + hashlib.sha256(b"psyche protected fixture marker v1").hexdigest()
        else:
            assert audit == {"protected_step_pending": packet}
            assert not read_records(db, "approval_consumption") and not read_records(db, "evidence")


def check_protected(home, baseline, workers, expire=False, lose_approval_ack=False):
    graph, result = original_graph(home, baseline)
    register(home, baseline, "marker", False, pair.KEY)
    key = "protect:marker:one"
    prepare = owner_command("prepare", adoptionKey=key, expectedRevision=1, automationId="marker")
    lookup = owner_command("lookup", adoptionKey=key)
    settle = pair.command("settle", adoptionKey=pair.KEY, result=result)
    before = evidence_counts(home)
    other = copy.deepcopy(baseline)
    alternate = home.root / "different-project"
    alternate.mkdir(mode=0o700)
    other["cwd"] = str(alternate)
    register(home, other, "other-project", False, pair.KEY)
    pair.expect_refusal(home, dict(prepare, automationId="other-project", adoptionKey="protect:other-project"),
                        "AUTHORITY_REQUIRED")
    assert evidence_counts(home) == before
    original_authority = executable_authority(home)
    pending = home.action(prepare)
    packet = pending["packet"]
    assert pending["status"] == pending["host"]["status"] == "pending"
    assert all(packet[field] == value for field, value in graph.items())
    with closing(read_db(home.data / "automation.sqlite3")) as db:
        parent = db.execute("SELECT r.invocation,r.attempt,t.execution FROM reservations r LEFT JOIN terminals t "
                            "ON r.execution=t.execution WHERE r.execution=?", (graph["graphId"],)).fetchone()
        assert parent == (graph["invocationId"], graph["attemptId"], None)
    assert packet["phase"] == "pending" and packet["decisionRef"] is None
    check_commitments(home, graph, packet)
    assert evidence_counts(home) == dict(before, requests=1, decisions=before["decisions"] + 1)
    home.daemon("restart")
    assert home.action(lookup)["host"] == pending["host"]
    held = evidence_counts(home)
    assert executable_authority(home) == original_authority
    ledger_witness(home, packet, False)
    if lose_approval_ack:
        with closing(read_db(home.data / "automation-protected-step.sqlite3")) as source:
            with closing(sqlite3.connect(home.root / "pending-history.sqlite3")) as target:
                source.backup(target)
        (home.root / "pending-history.sqlite3").chmod(0o600)
    configure(home, workers, True, False)
    disabled = operator(home, "protected-step", packet, expected=5)
    assert disabled == {"status": "trust_unavailable"}
    configure(home, workers, True, True)
    assert home.operator("protected-count") == {"status": "observed", "profile": PROFILE, "freshAdmission": True, "count": 0}
    pair.expect_refusal(home, settle, "APPROVAL_REQUIRED")
    approval = owner_command("approve", adoptionKey=key, **{
        field: packet[field] for field in ("approvalRef", "scopeDigest", "attemptId")
    })
    for field, wrong in (("approvalRef", "approval:other"), ("scopeDigest", "0" * 64), ("attemptId", "attempt-other")):
        pair.expect_refusal(home, dict(approval, **{field: wrong}), "ADOPTION_REPLAY_MISMATCH")
    assert evidence_counts(home) == held
    if expire:
        expires = datetime.fromisoformat(packet["expiresAt"].replace("Z", "+00:00"))
        seconds = (expires - datetime.now(timezone.utc)).total_seconds()
        assert 0 < seconds <= 301, "expected a live five-minute owner decision"
        report("waiting-for-original-signed-expiry", seconds=round(seconds), attempt=graph["attemptId"])
        time.sleep(seconds + 1)
        pair.expect_refusal(home, approval, "AUTHORITY_REQUIRED")
        home.daemon("restart")
        assert home.action(lookup)["host"] == pending["host"] and evidence_counts(home) == held
        ledger_witness(home, packet, False)
        report("expired-owner-consent-refused", attempt=graph["attemptId"], expiresAt=packet["expiresAt"], counts=held)
        return
    if lose_approval_ack:
        home.unread(approval)
        home.daemon("restart")
        observation = home.action(owner_command("reconcile", adoptionKey=key))
        assert observation["status"] == "applied" and observation["packet"] == packet
        approved_host = observation["host"]
        with closing(read_db(home.home / "coven.sqlite3")) as db:
            raw, = db.execute("SELECT packet FROM automation_psyche_protected_approvals_v1 WHERE adoption_key=?", (key,)).fetchone()
            authorized = json.loads(raw)
    else:
        approved = home.action(approval)
        assert approved["status"] == "approved"
        authorized = approved["packet"]
        approved_host = approved["host"]
    assert approved_host["status"] == "applied" and approved_host["decisionRef"] == authorized["decisionRef"]
    for field in (*graph, "scopeDigest", "stepId", "requestDigest", "approvalRef"):
        assert authorized[field] == packet[field]
    ledger_witness(home, authorized, True)
    check_commitments(home, graph, packet, authorized)
    after = evidence_counts(home)
    assert after == dict(held, markers=1, consumptions=1, threadsConsumptions=held["threadsConsumptions"] + 1)
    home.daemon("restart")
    assert home.action(lookup)["host"] == approved_host
    assert evidence_counts(home) == after
    pair.expect_refusal(home, approval, "AUTHORITY_REQUIRED")
    assert operator(home, "protected-step", authorized, expected=5) == {"status": "approval_already_consumed"}
    assert home.operator("protected-count") == {"status": "observed", "profile": PROFILE, "freshAdmission": True, "count": 1}
    assert evidence_counts(home) == after and executable_authority(home) == original_authority
    reconcile = home.action(owner_command("reconcile", adoptionKey=key))
    assert reconcile["host"] == approved_host and evidence_counts(home) == after
    receipt = home.action(settle)
    receipt_file = home.root / "protected-pair-terminal.json"
    fixture.write_private(receipt_file, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_file)
    assert verified["status"] == "verified" and verified["result"] == result
    check_commitments(home, graph, packet, authorized, receipt)
    assert operator(home, "protected-step", authorized, expected=5) == {"status": "approval_already_consumed"}
    pair.expect_refusal(home, dict(prepare, adoptionKey="protect:marker:after-settlement"), "ILLEGAL_TRANSITION")
    configure(home, workers, False, False)
    home.daemon("restart")
    retained = home.action(pair.command("reconcile", adoptionKey=pair.KEY))
    assert retained["receipt"] == receipt and retained["result"] == result
    ledger_witness(home, authorized, True)
    assert evidence_counts(home) == after and executable_authority(home) == original_authority
    report("6-additional-protected-step", graph=graph, before=before, held=held, afterRestart=after,
           receipt=receipt["baseReceipt"]["receiptId"], lostApprovalAck=lose_approval_ack)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("coven", "psyche", "digest", "verifier", "previous-coven", "previous-psyche"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--expiry-only", action="store_true",
                     help="wait for the real signed authorization to expire in a separate installed fixture")
    args = cli.parse_args()
    if not __debug__:
        cli.error("qualification requires enabled Python assertions")
    report("binary-identities", sha256={name: fixture.digest(path) for name, path in vars(args).items() if isinstance(path, Path)})
    workers = {"digest": args.digest, "verifier": args.verifier}
    with tempfile.TemporaryDirectory(prefix="psyche-step-", dir="/tmp") as root:
        home = fixture.Home(Path(root).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running():
            baseline = home.provision()
            configure(home, workers, True, True)
            if not args.expiry_only:
                check_proposal(home, baseline)
            check_protected(home, baseline, workers, expire=args.expiry_only)
    if args.expiry_only:
        return
    report("single-digest-rollback", **check_digest_rollback(args.coven, args.psyche, args.previous_coven, args.previous_psyche, workers))
    with tempfile.TemporaryDirectory(prefix="psyche-pair-rollback-", dir="/tmp") as root:
        home = fixture.Home(Path(root).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running():
            pair.qualify(home, workers, True)


if __name__ == "__main__":
    main()
