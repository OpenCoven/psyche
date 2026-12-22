"""Installed deterministic review recovery for #213. Never launches a familiar."""
import argparse
import json
import tempfile
from pathlib import Path

import qualify_installed as fixture
import qualify_pair as pair
import qualify_review as review
from qualify_installed import require
from repair_target import BASE, CHECK, FIXED, WRONG, digest, exercise


def run(home, workers, lane, other, previous):
    review.prepare(home, workers, lane)
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    home.unread(dispatch)
    before = review.ledger(home.data)
    rows, attempts, held = before
    require(held["implementer"] != held["reviewer"], "same worker")
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")

    def reconcile():
        return home.action(lane.command("reconcile", adoptionKey=pair.KEY))

    pending = reconcile()
    require(pending["disposition"] == "result_available" and pending["receipt"] is None,
            "lost acknowledgement must recover the original unsettled result")
    packet = home.action(lane.command("lookup", adoptionKey=pair.KEY))["packet"]
    result = pending["result"]
    execution = result["executionId"]
    require(attempts == [packet["invocation"]["attemptId"]]
            and {row["execution"] for row in rows.values()} == {execution}, "wrong association")
    lane.verify(packet, result)
    require(packet["request"]["text"] == lane.text, "unexpected proposal")
    path = home.root / "packet.json"
    fixture.write_private(path, json.dumps(packet))

    def inspect(proposal=lane.text, expected=0, identity=execution, config=None):
        return home.operator("review-inspect", "--packet", path, "--execution-id", identity,
                             "--proposal-digest", digest(proposal), config=config, expected=expected)

    view = inspect()
    require(view["status"] == "result_available" and "receiptId" not in view
            and view["attemptId"] == attempts[0] and view["proposalDigest"] == digest(lane.text)
            and view["reviewRule"] == "nonempty_signed_text" and view["reviewOutcome"] == "succeeded"
            and view["reviewerAssignment"] == result["workers"][1]["assignmentDigest"],
            "unexpected review view")
    replay = home.action(dispatch)
    require(replay["result"] == result and replay["packet"] == packet, "replay changed result")
    # Drop the settlement reply too. Reconcile before any further action.
    settle = lane.command("settle", adoptionKey=pair.KEY, result=result)
    home.unread(settle)
    home.daemon("restart")
    recovered = reconcile()
    receipt = recovered["receipt"]
    require(receipt and receipt["packet"] == packet and receipt["result"] == result,
            "settlement did not survive restart")
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    require(home.action(settle) == receipt and verified["result"] == result,
            "duplicate settlement changed evidence")
    settled = inspect()
    require(settled == dict(view, status="verified", receiptId=verified["receiptId"]),
            "verification changed historical evidence")
    require(inspect(other, 5) == {"status": "correlation_conflict"}, "revision accepted")
    for earlier in previous:
        require(all(earlier[k] != settled[k] for k in ("executionId", "receiptId", "attemptId"))
                and inspect(expected=5, identity=earlier["executionId"]) == {"status": "correlation_conflict"},
                "other installation accepted")
    require(pair.count_attempts(home) == 1 and lane.advertised(home)["counts"] == [1, 1]
            and review.ledger(home.data) == before and reconcile()["receipt"] == receipt,
            "recovery changed durable evidence")
    home.daemon("stop")
    restored = home.root / "restored"
    review.snap(home, restored)
    config = home.root / "offline.toml"
    lane.configure(home, config, restored, workers, False)
    require(inspect(config=config) == settled and review.ledger(restored) == before,
            "restored history differs")
    pair.report("restored-review", view=settled, dispatchRequests=2, settlementRequests=2,
                attempts=1, entries=[1, 1], ledger=pair.digest_json(rows),
                receiptDigest=pair.digest_json(receipt), workers=held)
    return settled


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("binaries", type=Path)
    cli.add_argument("--placement", choices=("a", "b"), help="requires integrated placement candidate")
    args = cli.parse_args()
    binaries = args.binaries.resolve(strict=True)
    workers = {k: binaries / f"psyche-{k}-worker" for k in review.ROLES}
    files = dict(workers, coven=binaries / "coven", psyche=binaries / "psyche")
    pair.report("binary-identities", sha256={k: fixture.digest(v) for k, v in files.items()})
    history = []
    for label, source, other in (("wrong", WRONG, FIXED), ("fixed", FIXED, WRONG),
                                 ("repeat", FIXED, WRONG)):
        with tempfile.TemporaryDirectory(dir="/tmp") as scratch:
            root = Path(scratch).resolve()
            controls = exercise(root / "repair")
            lane = review.ReviewLane(source)
            if args.placement:
                from qualify_placement import Placed
                lane = Placed(source)
                lane.selection = args.placement
            home = fixture.Home(root, files["coven"], files["psyche"])
            home.setup()
            with home.running():
                view = run(home, workers, lane, other, history)
            history.append(view)
            pair.report("offline-control", case=label, base=digest(BASE), verifier=digest(CHECK),
                        execution=view["executionId"], proposal=view["proposalDigest"],
                        result=controls[view["proposalDigest"]], baselineFailure=controls[digest(BASE)],
                        independentFamiliarReview=False)


if __name__ == "__main__":
    main()
