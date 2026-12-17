"""Run the installed working roles: an implementer result settles only with a reviewer's approval.

The installed binaries run unmodified and the runner grants nothing. macOS only, like the
runners it reuses. The profile is `coven.psyche.role-catalog.v2` (OpenCoven/psyche#157).

  approve   a proposal is approved by a different enrolled worker, settles, verifies and
            survives a restart with fresh admission disabled
  reject    an empty proposal is rejected: the aggregate fails and settles only as
            `review_rejected`
  refuse    a self-review, an unknown role and a widened grant are each refused with a
            structured denial, with no attempt and no lane entry
  lost-ack  both lanes commit and the owner never reads the reply: after a restart with fresh
            admission disabled the result is recovered on the original execution, attempt and
            role assignments, and settles once
  readback  a catalog v1 receipt settled by the previous pair verifies byte for byte on the
            current pair, which also enrolls the working roles
"""

import argparse
from contextlib import closing, contextmanager
import copy
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile

import qualify_installed as fixture
import qualify_pair as pair
import qualify_role as role
import placement_fixture

PROFILE = "coven.psyche.role-catalog.v2"
EXTENSION = "psyche.automation.role-catalog.v2"
RESULT = "psyche.automation.role-catalog-result.v2"
OUTCOME = "psyche.automation.review-outcome.v1"
CATALOG = "sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1"
ROLE_DIGESTS = {
    "implementer": "sha256:a26367d4acffe61019221a89b7fc149a0cba1fd7e812a53b30cc48fd901c1d09",
    "reviewer": "sha256:232266dbd48771a7920d0e872548663faf5c4ffbd032b904295d7478fea931f0",
}
ROLES = ("implementer", "reviewer")
STORES = ("automation.sqlite3", "automation-role-host.sqlite3", "automation-lane-host.sqlite3")
LANES = "automation-lane-host.sqlite3"
REJECTED = {"disposition": "failed", "recoveryDisposition": "not_required",
            "partialFailures": [{"step": "reviewer", "reason": "review_rejected", "recovered": False}]}


def sha(text):
    return "sha256:" + hashlib.sha256(text.encode()).hexdigest()


class ReviewLane:
    profile = PROFILE
    extension = EXTENSION
    result_profile = RESULT
    selection = None

    def __init__(self, text):
        self.text = text

    def command(self, op, **fields):
        return {"action": f"coven.automations.psyche.{op}.v1", "profile": self.profile, **fields}

    def request(self):
        return {"profile": self.profile, "operation": "propose-then-review", "text": self.text,
                "catalogDigest": CATALOG}

    def enrollment(self, workers, change=None):
        entries = [{"role": name, "id": f"qualify:{name}:review",
                    "executableDigest": f"sha256:{fixture.digest(path)}",
                    "familiarRestriction": "unrestricted"} for name, path in workers.items()]
        if change:
            change(entries)
        return entries

    def lines(self, workers, change=None):
        out = [f'[extensions."{self.extension}"]']
        for name, path in workers.items():
            out.append(f"{name}Executable = {json.dumps(str(path))}")
        out += [f'[extensions."{self.extension}".enrollment]', f'catalogDigest = "{CATALOG}"']
        for entry in self.enrollment(workers, change):
            out.append(f'[[extensions."{self.extension}".enrollment.workers]]')
            out += [f"{key} = {json.dumps(value)}" for key, value in entry.items()]
        return out

    def configure(self, home, target, data, workers, allow_fresh, change=None):
        fixture.write_config(target, data, home.sock, home.public_pin, allow_fresh=allow_fresh)
        fixture.write_private(target, target.read_text() + "\n".join(self.lines(workers, change)) + "\n")

    def advertised(self, home, config=None):
        return home.operator("pair-host-count", "--profile", self.profile, config=config)

    def verify(self, packet, result):
        """Recompute the whole aggregate from the signed packet and Psyche's pins."""
        invocation = packet["invocation"]
        enrolled = {w["role"]: w for w in invocation["workerEnrollment"]["workers"]}
        fixture.require(
            sorted(enrolled) == sorted(ROLES)
            and invocation["workerEnrollment"]["catalogDigest"] == CATALOG
            and all(w.get("familiarRestriction") == "unrestricted" for w in enrolled.values()),
            "the signed enrollment is not the unrestricted catalog v2 enrollment")
        fixture.require(
            enrolled["implementer"]["id"] != enrolled["reviewer"]["id"]
            and enrolled["implementer"]["executableDigest"] != enrolled["reviewer"]["executableDigest"],
            "the reviewer is not a different enrolled worker")
        grants = {"implementer": (["analysis.read"], "signed_input_read"), "reviewer": ([], "none")}
        admission = {
            "schema_version": "psyche.experimental.role_assignment.v1",
            "catalog_digest": CATALOG,
            "assignments": [
                {"role": name, "role_version": 1, "role_digest": ROLE_DIGESTS[name],
                 "enrollment": enrolled[name]["id"],
                 "effective_grant": {"capabilities": grants[name][0], "scope": grants[name][1]}}
                for name in ROLES
            ],
        }
        if self.selection:
            fixture.require(invocation["familiarSelections"] == self.expected,
                            "selected membership differs from the owner projection")
            admission.update(schema_version="psyche.experimental.role_assignment.v2",
                             familiar_selections=self.expected)
            placement_fixture.verify(self.data, result, admission)
        admitted = pair.digest_json(admission)
        read_scope = {"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                      "access": "read", "recursive": False}
        scopes = {"implementer": [read_scope], "reviewer": []}
        proposal = sha(packet["request"]["text"])
        rejected = packet["request"]["text"] == ""

        def assignment(name, dependency):
            value = {key: invocation[key] for key in (
                "profile", "producerInstance", "attemptId", "invocationKey", "requestDigest",
                "bindingDigest")}
            value.update(
                executionId=result["executionId"], invocationDigest=invocation["integrity"]["value"],
                worker={"role": name,
                        "enrollment": {"id": enrolled[name]["id"],
                                       "executableDigest": enrolled[name]["executableDigest"]},
                        "capabilities": grants[name][0], "scopes": scopes[name]},
                dependency=dependency, catalogDigest=CATALOG, admittedDigest=admitted)
            return pair.digest_json(value)

        retained = result.get("workers") or []
        fixture.require(len(retained) == 2, "the aggregate does not hold exactly two lanes")
        implementer = {"profile": OUTCOME, "outcome": "succeeded", "role": "implementer",
                       "assignmentDigest": assignment("implementer", None),
                       "outputDigest": proposal, "entryDigest": retained[0].get("entryDigest")}
        review = assignment("reviewer", pair.digest_json(implementer))
        reviewer = {"profile": OUTCOME, "outcome": "failed" if rejected else "succeeded",
                    "role": "reviewer", "assignmentDigest": review, "predecessorDigest": proposal,
                    "entryDigest": retained[1].get("entryDigest")}
        expected = {key: invocation[key] for key in (
            "producerInstance", "invocationKey", "attemptId", "requestDigest")}
        expected.update(profile=self.result_profile, executionId=result["executionId"], outputDigest=proposal,
                        catalogDigest=CATALOG, admittedDigest=admitted, outcome=reviewer["outcome"])
        if rejected:
            reviewer["failure"] = {"code": "review_rejected", "proposalDigest": proposal}
            expected["failedDependency"] = {"role": "reviewer", "assignmentDigest": review}
        else:
            reviewer["outputDigest"] = proposal
        expected["workers"] = [implementer, reviewer]
        fixture.require(result == expected, "the aggregate differs from the recomputed one")
        pair.report("review-recomputed", outcome=expected["outcome"], admittedDigest=admitted,
                    proposalDigest=proposal,
                    workers={name: enrolled[name]["id"] for name in ROLES},
                    assignments=[w["assignmentDigest"] for w in expected["workers"]])
        return expected


def snap(home, dest):
    dest.mkdir(mode=0o700)
    for name in STORES:
        with (closing(sqlite3.connect((home.data / name).as_uri() + "?mode=ro", uri=True)) as src,
              closing(sqlite3.connect(dest / name)) as dst):
            src.backup(dst)
        (dest / name).chmod(0o600)


def ledger(data):
    """Every retained lane row as a digest, plus the attempts and executions the lanes name."""
    rows = {}
    with closing(sqlite3.connect((data / LANES).as_uri() + "?mode=ro", uri=True)) as db:
        for table in ("plans", "claims", "entries", "results"):
            for row in db.execute(f"SELECT * FROM {table} ORDER BY 1, 2"):
                encoded = json.dumps([v.hex() if isinstance(v, bytes) else v for v in row])
                rows[f"{table}.{row[1] if table != 'plans' else 'plan'}"] = {
                    "execution": row[0], "sha256": hashlib.sha256(encoded.encode()).hexdigest()}
        attempts = [row[0] for row in db.execute("SELECT DISTINCT attempt FROM claims")]
        workers = dict(db.execute("SELECT role, worker FROM claims"))
    return rows, attempts, workers


def define(home, lane, restrictions=None, expected=200, key="create:pair:v1", change=None):
    definition = copy.deepcopy(home.definition)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = lane.request()
    definition["authority"]["psycheFamiliarRestrictions"] = (
        dict.fromkeys(ROLES, "unrestricted") if restrictions is None else restrictions)
    if change:
        change(definition)
    return home.action({"action": "coven.automations.definition.create.v1",
                        "adoptionKey": key, "definition": definition}, expected)


def prepare(home, workers, lane):
    home.definition = home.provision()
    fixture.write_private(home.project / "psyche-input.txt", lane.text)
    define(home, lane)
    lane.configure(home, home.cfg, home.data, workers, True)
    if lane.selection:
        lane.data = home.data
        lane.expected = placement_fixture.provision(home, lane, workers, lane.selection)
    advertised = lane.advertised(home)
    fixture.require(advertised["counts"] == [0, 0], "lane ledger already has entries")
    fixture.require(CATALOG in advertised.get("supportedCatalogs", []),
                    "the host does not advertise catalog v2")
    return advertised


def settle(home, lane, packet, result):
    """Settle and verify. A rejection settles only as `review_rejected`."""
    rejected = lane.text == ""
    receipt = home.action(lane.command("settle", adoptionKey=pair.KEY, result=result))
    outcome = receipt["baseReceipt"]["outcome"]
    fixture.require(outcome == (REJECTED if rejected else
                                {"disposition": "succeeded", "recoveryDisposition": "not_required"}),
                    f"the receipt outcome is {outcome}")
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result and verified["executionId"] == result["executionId"],
                    "the terminal receipt did not verify on the original execution")
    return receipt, receipt_path, verified


def run(home, workers, lane, advertised):
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    accepted = home.action(dispatch)
    packet, result = accepted["packet"], accepted["result"]
    fixture.require(packet["invocation"]["profile"] == lane.profile, "the packet names another profile")
    expected = lane.verify(packet, result)
    fixture.require(lane.advertised(home)["counts"] == [1, 1] and pair.count_attempts(home) == 1,
                    "expected one entry for each lane and one producer attempt")
    rows, attempts, held = ledger(home.data)
    fixture.require(attempts == [packet["invocation"]["attemptId"]]
                    and held["implementer"] != held["reviewer"],
                    "the lanes name another attempt or share a worker")
    fixture.require(home.action(dispatch) == accepted, "exact replay returned a different observation")

    # The implementer's result alone, or with the opposite verdict, never settles.
    forged = []
    alone = copy.deepcopy(result)
    alone["workers"].pop()
    forged.append(("no review", alone))
    twice = copy.deepcopy(result)
    twice["workers"][1] = copy.deepcopy(twice["workers"][0])
    forged.append(("the implementer twice", twice))
    own = copy.deepcopy(result)
    own["workers"][1]["role"] = "implementer"
    forged.append(("a self-approval", own))
    flipped = copy.deepcopy(result)
    if lane.text == "":
        proposal = flipped["outputDigest"]
        flipped["outcome"] = "succeeded"
        del flipped["failedDependency"]
        del flipped["workers"][1]["failure"]
        flipped["workers"][1].update(outcome="succeeded", outputDigest=proposal)
    else:
        flipped["outcome"] = flipped["workers"][1]["outcome"] = "failed"
    forged.append(("the opposite verdict", flipped))
    for name, changed in forged:
        status, reply = home.action_response(lane.command("settle", adoptionKey=pair.KEY, result=changed))
        fixture.require(status != 200, f"{name} settled")
        code = (reply.get("error") or reply.get("reason") or {}).get("code")
        pair.report("settlement-refused", presented=name, code=code, http=status)
    pending = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(pending["receipt"] is None, "a refused settlement left a receipt")

    receipt, receipt_path, verified = settle(home, lane, packet, result)
    pair.report("review-result", outcome=expected["outcome"], attempts=1, entries=[1, 1],
                attempt=packet["invocation"]["attemptId"], execution=result["executionId"],
                receipt=verified["receiptId"], receiptOutcome=receipt["baseReceipt"]["outcome"],
                workerAdmission=advertised.get("workerAdmission"), result=result)
    if lane.selection:
        placement_fixture.rollback(home)
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    reopened = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt
                    and reopened["stop"] is None, "restart changed the result or receipt")
    fixture.require(lane.advertised(home)["counts"] == [1, 1] and pair.count_attempts(home) == 1
                    and ledger(home.data) == (rows, attempts, held),
                    "restart entered a lane, created an attempt or changed a lane row")
    pair.report("verified-after-restart", freshAdmission=False, entries=[1, 1],
                receipt=verified["receiptId"])


def lost_ack(home, workers, lane):
    advertised = prepare(home, workers, lane)
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    home.unread(dispatch)
    fixture.require(pair.count_attempts(home) == 1 and lane.advertised(home)["counts"] == [1, 1],
                    "the lost acknowledgement changed the attempt or lane counts")
    before = ledger(home.data)
    if lane.selection:
        placement_fixture.rollback(home)
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    pending = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(pending["disposition"] == "result_available" and pending["receipt"] is None,
                    "restart lost the retained result or reported a receipt before settlement")
    result = pending["result"]
    packet = home.action(lane.command("lookup", adoptionKey=pair.KEY))["packet"]
    rows, attempts, held = before
    fixture.require(attempts == [packet["invocation"]["attemptId"]]
                    and {row["execution"] for row in rows.values()} == {result["executionId"]},
                    "the recovered result names another attempt or execution")
    replay = home.action(dispatch)
    fixture.require(replay["result"] == result and replay["packet"] == packet,
                    "dispatch replay returned a different result")
    lane.verify(packet, result)
    fixture.require(ledger(home.data) == before, "recovery changed a lane row")
    receipt, receipt_path, verified = settle(home, lane, packet, result)
    pair.report("lost-ack-recovered", attempt=attempts[0], execution=result["executionId"],
                receipt=verified["receiptId"], entries=[1, 1], attempts=1, freshAdmission=False,
                assignments=[w["assignmentDigest"] for w in result["workers"]], workers=held)
    home.daemon("restart")
    reopened = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt
                    and pair.count_attempts(home) == 1 and lane.advertised(home)["counts"] == [1, 1]
                    and ledger(home.data) == before,
                    "the second restart changed the result, receipt, attempt or ledger")
    home.daemon("stop")
    restored = home.root / "restored"
    snap(home, restored)
    config = home.root / "restored.toml"
    lane.configure(home, config, restored, workers, False)
    seen = home.operator("verify", "--receipt", receipt_path, config=config)
    fixture.require(seen == verified and lane.advertised(home, config)["counts"] == [1, 1],
                    "the complete restore changed the verified result or entries")
    pair.report("verified-after-restart-and-restore", receipt=verified["receiptId"], entries=[1, 1],
                freshAdmission=False, enrollment=advertised["workerEnrollment"])


def refuse(home, workers, lane):
    """Each refusal is a structured denial that creates no attempt and enters no lane."""
    home.definition = home.provision()
    fixture.write_private(home.project / "psyche-input.txt", lane.text)
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)

    def untouched(label):
        fixture.require(pair.count_attempts(home) == 0, f"{label}: an attempt exists")
        fixture.require(not any((home.data / name).exists() for name in STORES[1:]),
                        f"{label}: a role or lane store exists")

    def producer(label, payload, code):
        status, reply = home.action_response(payload)
        error = reply.get("error") or reply.get("reason") or {}
        fixture.require(status != 200 and isinstance(error, dict) and error.get("code") == code,
                        f"{label}: expected {code}, observed HTTP {status} {error}")
        untouched(label)
        return {"http": status, "code": code}

    def consumer(label, change):
        lane.configure(home, home.cfg, home.data, workers, True, change)
        reply = subprocess.run(
            [home.psyche, "--config", home.cfg, "automation", "pair-host-count", "--profile", PROFILE],
            env=home.env, cwd=home.root, capture_output=True, timeout=45, check=False)
        body = json.loads(reply.stdout)
        fixture.require(reply.returncode != 0 and body.get("status") == "trust_unavailable",
                        f"{label}: the consumer answered {body.get('status')}")
        untouched(label)
        return {"exit": reply.returncode, "status": body["status"]}

    # Widened grants are refused when the owner declares them, before any enrollment exists.
    def wider(definition):
        definition["authority"]["capabilities"] = ["analysis.read", "artifact.write"]
    pair.report("refused", case="widened-grant", surface="definition grant",
                producer=producer("wide grant", {
                    "action": "coven.automations.definition.create.v1", "adoptionKey": "create:wide:v1",
                    "definition": define_only(home, lane, wider)}, "VALIDATION_FAILED"))
    pair.report("refused", case="unknown-role", surface="definition restriction",
                producer=producer("unknown restriction", {
                    "action": "coven.automations.definition.create.v1", "adoptionKey": "create:role:v1",
                    "definition": define_only(home, lane, None, {"implementer": "unrestricted",
                                                                 "approver": "unrestricted"})},
                    "VALIDATION_FAILED"))
    define(home, lane)

    def same_worker(entries):
        entries[1]["id"] = entries[0]["id"]

    def same_executable(entries):
        entries[1]["executableDigest"] = entries[0]["executableDigest"]

    def implementer_twice(entries):
        entries[1]["role"] = "implementer"

    def unknown_role(entries):
        entries[1]["role"] = "approver"

    def v1_role(entries):
        entries[1]["role"] = "verifier"

    def own_grant(entries):
        entries[1]["capabilities"] = ["analysis.read"]

    for case, surface, change in (
            ("self-review", "one worker ID in both roles", same_worker),
            ("self-review", "one executable in both roles", same_executable),
            ("self-review", "the implementer role twice", implementer_twice),
            ("unknown-role", "a role outside catalog v2", unknown_role),
            ("unknown-role", "a catalog v1 role", v1_role),
            ("widened-grant", "a reviewer enrollment carrying its own grant", own_grant)):
        denied = consumer(surface, change)
        pair.report("refused", case=case, surface=surface, consumer=denied,
                    producer=producer(surface, dispatch, "CAPABILITY_UNSUPPORTED"))

    # The same home then runs the honest enrollment, so each refusal was the enrollment's.
    lane.configure(home, home.cfg, home.data, workers, True)
    advertised = lane.advertised(home)
    fixture.require(advertised["counts"] == [0, 0], "a refused enrollment entered a lane")
    run(home, workers, lane, advertised)


def define_only(home, lane, change=None, restrictions=None):
    definition = copy.deepcopy(home.definition)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = lane.request()
    definition["authority"]["psycheFamiliarRestrictions"] = (
        dict.fromkeys(ROLES, "unrestricted") if restrictions is None else restrictions)
    if change:
        change(definition)
    return definition


def readback(args, workers, lane):
    """A catalog v1 receipt of the previous pair, read byte for byte by the current pair."""
    old_workers = {"digest": args.digest, "verifier": args.verifier}
    v1 = role.RoleLane()

    def raw_verify(home, path):
        reply = subprocess.run([home.psyche, "--config", home.cfg, "automation", "verify", "--receipt", path],
                               env=home.env, cwd=home.root, capture_output=True, timeout=45, check=False)
        fixture.require(reply.returncode == 0, f"verify exited {reply.returncode}")
        return reply.stdout

    def stores(root):
        return {str(path.relative_to(root)): hashlib.sha256(path.read_bytes()).hexdigest()
                for path in sorted(root.rglob("*.sqlite3*")) if path.is_file()}

    with tempfile.TemporaryDirectory(prefix="psyche-review-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        prev = fixture.Home(root, args.previous_coven, args.previous_psyche)
        prev.setup()
        path = root / "receipt.json"
        with prev.running():
            role.prepare(prev, old_workers, v1)
            accepted = prev.action(v1.command("dispatch", automationId="pair", expectedRevision=1,
                                              adoptionKey=pair.KEY))
            v1.verify(prev, accepted["packet"], accepted["result"])
            receipt = prev.action(v1.command("settle", adoptionKey=pair.KEY, result=accepted["result"]))
            fixture.write_private(path, json.dumps(receipt))
            v1.configure(prev, prev.cfg, prev.data, old_workers, False)
            before = raw_verify(prev, path)
            attempts = pair.count_attempts(prev)
        backup = root.with_name("pre-change")
        shutil.copytree(root, backup)
        sealed = stores(backup)
        pair.report("pre-change-backup", attempts=attempts, stores=len(sealed), profile=role.PROFILE,
                    receipt=hashlib.sha256(path.read_bytes()).hexdigest(),
                    verified=hashlib.sha256(before).hexdigest())

        cur = copy.copy(prev)
        cur.coven, cur.psyche = args.coven, args.psyche

        @contextmanager
        def restored(home, extra):
            live = root.with_name("retired-" + str(len(list(root.parent.glob("retired-*")))))
            root.rename(live)
            shutil.copytree(backup, root)
            v1.configure(home, home.cfg, home.data, old_workers, False)
            if extra:
                # The current owner also enrolls the working roles.
                fixture.write_private(home.cfg, home.cfg.read_text() + "\n".join(lane.lines(workers)) + "\n")
            fixture.write_private(home.bridge / "integration.json", json.dumps({
                "executable": str(home.psyche), "executableSha256": fixture.digest(home.psyche)}))
            yield

        def served(home, label, working=False):
            reopened = home.action(v1.command("reconcile", adoptionKey=pair.KEY))
            fixture.require(reopened["receipt"] == receipt and reopened["result"] == accepted["result"]
                            and reopened.get("stop") is None, f"{label}: the catalog v1 receipt changed")
            fixture.require(pair.count_attempts(home) == attempts
                            and v1.advertised(home)["counts"] == [1, 1],
                            f"{label}: an attempt was created or a worker entered")
            fixture.require(raw_verify(home, path) == before,
                            f"{label}: the verification differs from the previous reader's bytes")
            fixture.require(not working or lane.advertised(home)["counts"] == [0, 0],
                            f"{label}: a working role entered")

        with restored(cur, True):
            fixture.require(raw_verify(cur, path) == before,
                            "offline current reader: the verification bytes differ")
            fixture.require(v1.advertised(cur)["counts"] == [1, 1]
                            and lane.advertised(cur)["counts"] == [0, 0],
                            "offline current reader changed an entry count")
            pair.report("current-reader-offline", byteIdentical=True, freshAdmission=False,
                        entries=[1, 1], workingRoleEntries=[0, 0])
            with cur.running():
                served(cur, "current pair", True)
            with cur.running():
                served(cur, "current pair after restart", True)
            pair.report("current-pair-serves-catalog-v1-receipt", attempts=attempts, entries=[1, 1],
                        workingRoleEntries=[0, 0], freshAdmission=False, byteIdentical=True)
        fixture.require(stores(backup) == sealed, "the matched backup changed")
        with restored(prev, False):
            with prev.running():
                served(prev, "previous pair on the matched backup")
        pair.report("rollback-on-matched-backup", attempts=attempts, entries=[1, 1],
                    previousIssuer=fixture.digest(args.previous_coven),
                    previousConsumer=fixture.digest(args.previous_psyche))


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    binary = lambda path: Path(path).resolve(strict=True)  # noqa: E731
    for name in ("coven", "psyche", "implementer", "reviewer"):
        cli.add_argument(f"--{name}", required=True, type=binary)
    for name in ("previous-coven", "previous-psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", type=binary, help="readback only")
    cli.add_argument("--case", required=True,
                     choices=("approve", "reject", "refuse", "lost-ack", "readback"))
    cli.add_argument("--placement", choices=("a", "b"), help="v3 exact Builder role")
    args = cli.parse_args()
    lane = ReviewLane("" if args.case == "reject" else fixture.TEXT)
    if args.placement:
        if args.case not in ("approve", "reject", "lost-ack"):
            cli.error("placement supports approve, reject and lost-ack")
        lane.selection = args.placement
        lane.profile = "coven.psyche.role-catalog.v3"
        lane.extension = "psyche.automation.role-catalog.v3"
        lane.result_profile = "psyche.automation.role-catalog-result.v3"
    pair.report("binary-identities", case=args.case, profile=lane.profile,
                sha256={key: fixture.digest(value) for key, value in vars(args).items()
                        if isinstance(value, Path)})
    workers = {"implementer": args.implementer, "reviewer": args.reviewer}
    if args.case == "readback":
        missing = [n for n in ("previous_coven", "previous_psyche", "digest", "verifier")
                   if getattr(args, n) is None]
        fixture.require(not missing, f"readback needs {missing}")
        readback(args, workers, lane)
        return
    with tempfile.TemporaryDirectory(prefix="psyche-review-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, args.coven, args.psyche)
        home.setup()
        with home.running():
            if args.case == "lost-ack":
                lost_ack(home, workers, lane)
            elif args.case == "refuse":
                refuse(home, workers, lane)
            else:
                run(home, workers, lane, prepare(home, workers, lane))


if __name__ == "__main__":
    main()
