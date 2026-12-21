"""One installed, disposable issuer and one persistent consumer for placed review."""
import copy
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

import placement_fixture as owner
import qualify_installed as fixture
import qualify_interrupt as interrupt
import qualify_pair as pair
import qualify_review as review
import qualify_stop as stop
from qualify_installed import require
from qualify_pair import digest_json, report


class Placed(review.ReviewLane):
    profile = "coven.psyche.role-catalog.v3"
    extension = "psyche.automation.role-catalog.v3"
    result_profile = "psyche.automation.role-catalog-result.v3"
    selection = "a"
    expectation = None


def counts(home, lane):
    return [pair.count_attempts(home), *lane.advertised(home)["counts"]]


def dispatch(lane, key):
    return lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=key)


def deny(home, lane, name):
    before = counts(home, lane)
    status, response = home.action_response(dispatch(lane, "denied:" + name))
    code = (response.get("error") or response.get("reason") or {}).get("code")
    after = counts(home, lane)
    report("denied", case=name, http=status, code=code, before=before, after=after)
    require(status == 403 and code == "AUTHORITY_REQUIRED" and before == after, name)


def inspect(home, lane, key, receipt, expected):
    reopened = home.action(lane.command("reconcile", adoptionKey=key))
    require(reopened["receipt"] == receipt and reopened["result"] == receipt["result"], "history changed")
    path = home.root / "inspect.json"
    fixture.write_private(path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", path)
    require(verified["result"] == receipt["result"] and verified["receiptId"] == receipt["baseReceipt"]["receiptId"],
            "receipt mismatch")
    lane.expected = expected
    lane.verify(receipt["packet"], receipt["result"])
    report("history", key=key, receipt=verified["receiptId"], digest=digest_json(receipt))


def crossed(home, lane, key, own, other):
    status, body = home.action_response(lane.command("settle", adoptionKey=key, result=other["result"]))
    code = (body.get("error") or body.get("reason") or {}).get("code")
    require(status == 409 and code == "ADOPTION_REPLAY_MISMATCH", "crossed result")
    for fields in [("baseReceipt", "receiptEvidence"), ("packet",), ("result",)]:
        mixed = dict(own)
        for field in fields:
            mixed[field] = other[field]
        path = home.root / "mixed.json"
        fixture.write_private(path, json.dumps(mixed))
        run = subprocess.run([home.psyche, "--config", home.cfg, "automation", "verify", "--receipt", path],
                             cwd=home.root, env=home.env, capture_output=True, timeout=30)
        why = json.loads(run.stdout)["status"]
        report("crossed", key=key, settlement=code, substituted=fields, status=why, exit=run.returncode)
        require(run.returncode == 5 and why in ("correlation_conflict", "untrusted_producer"), "crossed receipt")


def select(policy, role, active):
    value = copy.deepcopy(policy)
    identity = value["identities"][0]
    identity["roles"][0]["active"] = active
    value["choices"][0].update(roleId=role, snapshotDigest=digest_json(identity))
    return value


def lifecycle(home, workers, lane):
    policy = home.home / "psyche-placement-v3.json"
    original = json.loads(policy.read_bytes())
    enrollment = lane.advertised(home)["workerEnrollment"]
    pin = home.public_pin
    stores = [home.home / "coven.sqlite3", home.data]
    fingerprint = [(p.stat().st_dev, p.stat().st_ino) for p in stores]
    history = []

    def assign(key, role, active=True, lost=False):
        value = select(original, role, active)
        owner.authorize(home, value)
        expected = copy.deepcopy(initial)
        expected[0].update(choice=value["choices"][0], snapshot=value["identities"][0])
        lane.expected = expected
        request = dispatch(lane, key)
        if lost:
            home.unread(request)
            before = review.ledger(home.data)
            owner.rollback(home)
            home.daemon("restart")
            pending = home.action(lane.command("reconcile", adoptionKey=key))
            require(pending["receipt"] is None and pending["disposition"] == "result_available", "lost result")
            accepted = home.action(request)
            require(accepted["result"] == pending["result"] and before == review.ledger(home.data), "re-entry")
        else:
            accepted = home.action(request)
        packet, result = accepted["packet"], accepted["result"]
        lane.verify(packet, result)
        inv = packet["invocation"]
        require(inv["workerEnrollment"] == enrollment and inv["authentication"]["keyId"] == pin["keyId"]
                and inv["producerInstance"] == pin["producerInstance"] and inv["invocationKey"] == key
                and inv["attemptId"] == result["attemptId"], "authority changed")
        receipt = home.action(lane.command("settle", adoptionKey=key, result=result))
        require(receipt["packet"] == packet and receipt["result"] == result, "settlement substitution")
        history.append((key, receipt, expected))
        require(counts(home, lane) == [len(history)] * 3, "duplicate entry")
        require(fingerprint == [(p.stat().st_dev, p.stat().st_ino) for p in stores], "store replaced")
        report("assigned", key=key, lostAck=lost, role=role, instance=inv["producerInstance"],
               keyDigest=digest_json(pin), enrollment=digest_json(enrollment), identity=expected[0]["snapshot"]["identityDigest"],
               store=digest_json(fingerprint), attempt=inv["attemptId"], execution=result["executionId"],
               admission=result["admittedDigest"], receipt=receipt["baseReceipt"]["receiptId"],
               packet=digest_json(packet), result=digest_json(result), counts=counts(home, lane))
        inspect(home, lane, key, receipt, expected)

    initial = lane.expected
    assign("placed:a", "a")
    old = policy.read_bytes()
    assign("placed:b", "b")
    a, b = [row[1] for row in history]
    require(a["result"]["admittedDigest"] != b["result"]["admittedDigest"], "same admission")
    require(history[0][2][0]["snapshot"] == history[1][2][0]["snapshot"], "membership changed")
    crossed(home, lane, "placed:a", a, b)
    crossed(home, lane, "placed:b", b, a)
    owner.authorize(home, select(original, "a", False))
    deny(home, lane, "revoked-a")
    home.daemon("restart")
    deny(home, lane, "revoked-restart")
    fixture.write_private(policy, old.decode())
    deny(home, lane, "replayed-authorization")
    home.daemon("restart")
    deny(home, lane, "replayed-restart")
    assign("placed:b-only", "b", False)
    for key, receipt, expected in history:
        inspect(home, lane, key, receipt, expected)
    assign("placed:restored", "a")
    assign("placed:lost", "b", lost=True)
    home.daemon("restart")
    for key, receipt, expected in history:
        inspect(home, lane, key, receipt, expected)
    require(counts(home, lane) == [5, 5, 5], "history re-entered")
    for field in ("attemptId", "executionId"):
        require(len({r["result"][field] for _, r, _ in history}) == 5, "identity reused")
    report("lifecycle-complete", counts=counts(home, lane))


def interrupt_case(home, pid, workers, lane, case):
    point, expected = {
        "host": ("before-host-challenge", [1, 0, 0]),
        "first": ("before-implementer-permit", [1, 0, 0]),
        "between": ("before-reviewer-permit", [1, 1, 0]),
        "claimed": ("after-implementer-claim", [1, 1, 0]),
        "crash": ("after-implementer-claim", [1, 0, 0]),
    }[case]
    gate = interrupt.QualificationGate(home, point)
    gate.install(home, lane)
    key = "interrupt:" + case
    response = {}

    def send():
        response["status"], response["body"] = home.action_response(dispatch(lane, key))

    caller = threading.Thread(target=send)
    caller.start()
    try:
        gate.wait()
        before = counts(home, lane)
        require(before == ([1, 1, 0] if case == "between" else [1, 0, 0]), "wrong hold point")
        if case == "crash":
            child = stop.child(pid, " automation adopt ", "missing adopter")
            os.kill(child, signal.SIGKILL)
            interrupt.wait_for(lambda: not interrupt.alive(child), "adopter still alive")
        else:
            current = json.loads((home.home / "psyche-placement-v3.json").read_bytes())
            index = int(case == "between")
            member = current["identities"][index]
            member["roles"][0]["active"] = False
            current["choices"][index]["snapshotDigest"] = digest_json(member)
            owner.authorize(home, current)
    finally:
        gate.release()
        caller.join(55)
    require(not caller.is_alive() and "body" in response, "missing dispatch response")
    after = counts(home, lane)
    report("interrupted", case=case, point=point, before=before, after=after, **interrupt.refusal(response))
    denial = (422, "ILLEGAL_TRANSITION") if case == "crash" else (403, "AUTHORITY_REQUIRED")
    require(after == expected and (response["status"], interrupt.refusal(response)["code"]) == denial,
            "unexpected worker entry or success")
    packet = home.action(lane.command("lookup", adoptionKey=key))["packet"]
    invocation = packet["invocation"]
    require(invocation["familiarSelections"] == lane.expected, "wrong interrupted role")
    lane.configure(home, home.cfg, home.data, workers, True)
    home.daemon("restart")
    owner.provision(home, lane, workers, "b")
    replay = home.action_response(dispatch(lane, key))
    state = home.action(lane.command("reconcile", adoptionKey=key))
    retained = home.action(lane.command("lookup", adoptionKey=key))["packet"]
    report("interrupted-replay", case=case, status=replay[0], disposition=state["disposition"],
           attempt=invocation["attemptId"], packet=digest_json(packet), counts=counts(home, lane))
    expected_state = "permit_withheld" if case == "host" else "indeterminate"
    require(state["disposition"] == expected_state, "wrong recovery disposition")
    require(retained == packet and replay[0] == 422 and not state.get("receipt")
            and not state.get("result") and counts(home, lane) == expected, "unsafe replay")


def overlap(home, workers, lane, case):
    policy, _ = owner.projection(home, lane, workers, "a")
    if case != "definition":
        policy["automationId"] = "separate"
    for index, worker in enumerate(policy["enrollment"]["workers"]):
        if case != "worker" or index != 1:
            worker["id"] = "reserved-" + worker["role"]
            policy["choices"][index]["enrollment"] = worker["id"]
        if case != "executable" or index != 0:
            worker["executableDigest"] = digest_json("reserved-" + worker["role"])
    for enabled in (True, False):
        policy["enabled"] = enabled
        owner.authorize(home, policy)
        if case != "unrelated":
            deny(home, lane, case + ("-active" if enabled else "-disabled"))
    (home.home / "psyche-placement-v3.json").unlink()
    home.daemon("restart")
    if case == "unrelated":
        review.run(home, workers, lane, lane.advertised(home))
    else:
        deny(home, lane, case + "-missing-restarted")


def main():
    binaries = Path(sys.argv[1]).resolve()
    workers = {k: binaries / f"psyche-{k}-worker" for k in review.ROLES}
    case = sys.argv[2]
    with tempfile.TemporaryDirectory(dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "test"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, binaries / "coven", binaries / "psyche")
        home.setup()
        with home.running() as pid:
            generic = case in ("definition", "worker", "executable", "unrelated")
            lane = review.ReviewLane(fixture.TEXT) if generic else Placed(fixture.TEXT)
            review.prepare(home, workers, lane)
            if generic:
                overlap(home, workers, lane, case)
            elif case == "switch":
                lifecycle(home, workers, lane)
            else:
                interrupt_case(home, pid, workers, lane, case)


if __name__ == "__main__":
    main()
