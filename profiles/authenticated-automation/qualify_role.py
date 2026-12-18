"""Run the installed role-catalog pair through worker admission, with and without a stop.

The runner swaps a role-catalog lane into the pair, stop and interruption runners. The installed
binaries run unmodified and the runner grants nothing. macOS only, like the runners it reuses.
`RoleLane` is the lane `qualify_role_interrupt.py` also uses. Written by the #99 lane for #127.

  pair     dispatch, both lanes admitted, settle, verify, restart
  before   the owner stop commits before the producer issues the host permit
  between  it commits while the digest worker runs, before the verifier is admitted
  race     it commits after both workers were admitted, while the verifier's result is held
"""

import argparse
from contextlib import closing
import copy
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile

import qualify_installed as fixture
import qualify_pair as pair
import qualify_stop as stop

PROFILE = "coven.psyche.role-catalog.v1"
EXTENSION = "psyche.automation.role-catalog.v1"
RESULT = "psyche.automation.role-catalog-result.v1"
CATALOG = "sha256:82a3236df417fa7dfa109838c7af48ceebe76aaa0528361a09f32b40e637e19e"
ROLE_DIGESTS = {
    "digest": "sha256:6028e104728f4943b004dc188c2aedee94fceb7172549c15b9c752cfcb4bf14a",
    "verifier": "sha256:0bfd6d8eb3745125129d2ef983a9eae9b025c3327802e5207cf6433017ebab32",
}
ROLE_LEDGER = "automation-role-host.sqlite3"
RESTRICTIONS = {"digest": "unrestricted", "verifier": "unrestricted"}


class RoleLane:
    expectation = None
    extension = EXTENSION
    profile = PROFILE

    def command(self, op, **fields):
        return {"action": f"coven.automations.psyche.{op}.v1", "profile": PROFILE, **fields}

    def request(self):
        return {"profile": PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
                "catalogDigest": CATALOG}

    def configure(self, home, target, data, workers, allow_fresh):
        fixture.write_config(target, data, home.sock, home.public_pin, allow_fresh=allow_fresh)
        lines = [f'[extensions."{EXTENSION}"]']
        for role, path in workers.items():
            lines.append(f"{role}Executable = {json.dumps(str(path))}")
        lines += [f'[extensions."{EXTENSION}".enrollment]', f'catalogDigest = "{CATALOG}"']
        for role, path in workers.items():
            lines += [
                f'[[extensions."{EXTENSION}".enrollment.workers]]',
                f'role = "{role}"',
                f'id = "qualify:{role}:role"',
                f'executableDigest = "sha256:{fixture.digest(path)}"',
                'familiarRestriction = "unrestricted"',
            ]
        fixture.write_private(target, target.read_text() + "\n".join(lines) + "\n")

    def advertised(self, home, config=None):
        return home.operator("pair-host-count", "--profile", PROFILE, config=config)

    def verify(self, home, packet, result):
        """Recompute both assignment digests from the signed packet and Psyche's pins."""
        invocation = packet["invocation"]
        enrolled = {w["role"]: w for w in invocation["workerEnrollment"]["workers"]}
        fixture.require(
            invocation["workerEnrollment"]["catalogDigest"] == CATALOG
            and all(w.get("familiarRestriction") == "unrestricted" for w in enrolled.values()),
            "the signed enrollment is not the unrestricted catalog v1 enrollment")
        grants = {"digest": (["analysis.read"], "signed_input_read"), "verifier": ([], "none")}
        admitted = pair.digest_json({
            "schema_version": "psyche.experimental.role_assignment.v1",
            "catalog_digest": CATALOG,
            "assignments": [
                {"role": role, "role_version": 1, "role_digest": ROLE_DIGESTS[role],
                 "enrollment": enrolled[role]["id"],
                 "effective_grant": {"capabilities": grants[role][0], "scope": grants[role][1]}}
                for role in ("digest", "verifier")
            ],
        })
        fixture.require(result["profile"] == RESULT and result["catalogDigest"] == CATALOG
                        and result["admittedDigest"] == admitted,
                        "the aggregate does not commit catalog v1 and the recomputed admitted set")
        read_scope = {"kind": "filesystem", "root": "project", "path": "psyche-input.txt",
                      "access": "read", "recursive": False}
        workers = [
            {"role": "digest",
             "enrollment": {"id": enrolled["digest"]["id"],
                            "executableDigest": enrolled["digest"]["executableDigest"]},
             "capabilities": ["analysis.read"], "scopes": [read_scope]},
            {"role": "verifier",
             "enrollment": {"id": enrolled["verifier"]["id"],
                            "executableDigest": enrolled["verifier"]["executableDigest"]},
             "capabilities": [], "scopes": []},
        ]
        dependency = None
        for worker, retained in zip(workers, result["workers"]):
            assignment = {key: invocation[key] for key in (
                "profile", "producerInstance", "attemptId", "invocationKey", "requestDigest",
                "bindingDigest")}
            assignment.update(executionId=result["executionId"],
                              invocationDigest=invocation["integrity"]["value"],
                              worker=worker, dependency=dependency,
                              catalogDigest=CATALOG, admittedDigest=admitted)
            fixture.require(retained["role"] == worker["role"]
                            and retained["assignmentDigest"] == pair.digest_json(assignment),
                            f"the {worker['role']} assignment differs from the recomputed one")
            dependency = pair.digest_json(retained)
        pair.report("role-assignments-recomputed", admittedDigest=admitted,
                    assignments=[w["assignmentDigest"] for w in result["workers"]])


plain_snap = pair.snap


def snap(home, dest):
    """The pair backup plus the role host store, which holds the role binding."""
    plain_snap(home, dest)
    source = home.data / ROLE_LEDGER
    if source.is_file():
        with (closing(sqlite3.connect(source.as_uri() + "?mode=ro", uri=True)) as src,
              closing(sqlite3.connect(dest / ROLE_LEDGER)) as dst):
            src.backup(dst)
        (dest / ROLE_LEDGER).chmod(0o600)


def prepare(home, workers, lane):
    """Define the automation with the catalog pin and the declared familiar restrictions."""
    definition = copy.deepcopy(home.provision())
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = lane.request()
    definition["authority"]["psycheFamiliarRestrictions"] = dict(RESTRICTIONS)
    home.action({"action": "coven.automations.definition.create.v1",
                 "adoptionKey": "create:pair:v1", "definition": definition})
    lane.configure(home, home.cfg, home.data, workers, True)
    advertised = lane.advertised(home)
    fixture.require(advertised["counts"] == [0, 0], "worker ledger already has entries")
    fixture.require(advertised.get("supportedCatalogs") == [CATALOG], "the host does not advertise catalog v1")
    return advertised


def happy(home, workers, lane, advertised):
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    accepted = home.action(dispatch)
    packet, result = accepted["packet"], accepted["result"]
    expected = "sha256:" + hashlib.sha256(fixture.TEXT.encode()).hexdigest()
    fixture.require(packet["invocation"]["profile"] == PROFILE and result["outputDigest"] == expected
                    and [w["role"] for w in result["workers"]] == ["digest", "verifier"],
                    "the role-catalog result does not correlate")
    fixture.require(lane.advertised(home)["counts"] == [1, 1] and pair.count_attempts(home) == 1,
                    "expected two entries and one producer attempt")
    fixture.require(home.action(dispatch) == accepted, "exact replay returned a different observation")
    lane.verify(home, packet, result)
    receipt = home.action(lane.command("settle", adoptionKey=pair.KEY, result=result))
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result, "terminal receipt did not verify")
    pair.report("role-catalog-result", attempts=1, entries=[1, 1],
                attempt=packet["invocation"]["attemptId"], execution=result["executionId"],
                receipt=verified["receiptId"], workerAdmission=advertised.get("workerAdmission"),
                result=result)
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    reopened = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt
                    and reopened["stop"] is None,
                    "restart changed the role-catalog result or receipt")
    fixture.require(lane.advertised(home)["counts"] == [1, 1] and pair.count_attempts(home) == 1,
                    "restart entered a worker or created another attempt")
    pair.report("verified-after-restart", freshAdmission=False, entries=[1, 1],
                receipt=verified["receiptId"])


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--case", required=True, choices=("pair", "before", "between", "race"))
    args = cli.parse_args()
    lane = RoleLane()
    # A restore needs the role binding with the other stores.
    pair.snap = snap
    pair.report("binary-identities", case=args.case, profile=PROFILE,
                sha256={key: fixture.digest(value) for key, value in vars(args).items()
                        if isinstance(value, Path)})
    workers = {"digest": args.digest, "verifier": args.verifier}
    with tempfile.TemporaryDirectory(prefix="psyche-role-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, args.coven, args.psyche)
        home.setup()
        gate = stop.QualificationGate(home, args.case) if args.case != "pair" else None
        with home.running() as daemon:
            advertised = prepare(home, workers, lane)
            pair.report("advertised", case=args.case, profile=PROFILE,
                        workerAdmission=advertised.get("workerAdmission"),
                        supportedCatalogs=advertised.get("supportedCatalogs"), entries=advertised["counts"])
            if args.case == "pair":
                happy(home, workers, lane, advertised)
                return
            gate.install(home, lane)
            dispatch, reply, attempt, held = stop.run(home, daemon, args.case, lane, gate)
            if args.case == "race":
                stop.completed(home, workers, lane, dispatch, reply, attempt, advertised)
            else:
                stop.withheld(home, workers, args.case, lane, dispatch, reply, attempt, held, advertised)


if __name__ == "__main__":
    main()
