"""Interrupt and recover the installed role-catalog pair on its original assignment.

The delivered `qualify_interrupt.qualify` runs unmodified with the role-catalog lane from
`qualify_role.py`. The installed binaries run unmodified and the runner grants nothing. macOS only.

  before    kill Psyche while the verifier waits to commit its terminal result: stays indeterminate
  control   hold the same write and release it without a kill
  lost-ack  both lanes commit and the owner never reads the reply: after a restart with fresh
            admission disabled the producer recovers the result on the original execution,
            attempt and role assignments, and settles it once

There is no `after` case. `qualify_interrupt` holds Psyche after the terminal commit with the
data-directory lock, which Psyche takes only for a packet that can carry a protected step. A
role-catalog packet cannot, so nothing outside the process holds that point. `lost-ack` is the
recovery case for a committed result.
"""

import argparse
import json
from pathlib import Path
import tempfile

import qualify_installed as fixture
import qualify_interrupt as interrupt
import qualify_pair as pair
import qualify_role as role


def lost_ack(home, workers, lane):
    advertised = role.prepare(home, workers, lane)
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    home.unread(dispatch)
    fixture.require(pair.count_attempts(home) == 1 and lane.advertised(home)["counts"] == [1, 1],
                    "the lost acknowledgment changed the attempt or worker counts")
    before = interrupt.ledger(home.data)
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    pending = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(pending["disposition"] == "result_available" and pending["receipt"] is None,
                    "restart lost the retained result or reported a receipt before settlement")
    result = pending["result"]
    packet = home.action(lane.command("lookup", adoptionKey=pair.KEY))["packet"]
    rows, attempts = before
    fixture.require(attempts == [packet["invocation"]["attemptId"]]
                    and {row["execution"] for row in rows.values()} == {result["executionId"]},
                    "the recovered result names another attempt or execution")
    replay = home.action(dispatch)
    fixture.require(replay["result"] == result and replay["packet"] == packet,
                    "dispatch replay returned a different result")
    lane.verify(home, packet, result)
    fixture.require(interrupt.ledger(home.data) == before, "recovery changed a worker ledger row")
    receipt = home.action(lane.command("settle", adoptionKey=pair.KEY, result=result))
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result and verified["executionId"] == result["executionId"],
                    "the receipt did not verify on the original execution")
    pair.report("lost-ack-recovered", attempt=attempts[0], execution=result["executionId"],
                receipt=verified["receiptId"], entries=[1, 1], attempts=1, freshAdmission=False)
    home.daemon("restart")
    reopened = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt
                    and pair.count_attempts(home) == 1 and lane.advertised(home)["counts"] == [1, 1]
                    and interrupt.ledger(home.data) == before,
                    "the second restart changed the result, receipt, attempt or ledger")
    home.daemon("stop")
    restored = home.root / "restored"
    pair.snap(home, restored)
    fixture.require((restored / role.ROLE_LEDGER).is_file(), "the restore has no role host store")
    config = home.root / "restored.toml"
    lane.configure(home, config, restored, workers, False)
    seen = home.operator("verify", "--receipt", receipt_path, config=config)
    fixture.require(seen == verified and lane.advertised(home, config)["counts"] == [1, 1],
                    "the complete restore changed the verified result or entries")
    pair.report("verified-after-restart-and-restore", receipt=verified["receiptId"], entries=[1, 1],
                freshAdmission=False, enrollment=advertised["workerEnrollment"])


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--case", required=True, choices=("before", "control", "lost-ack"))
    args = cli.parse_args()
    lane = role.RoleLane()
    # The delivered runner defines the automation and takes the restore copy through these two
    # names. The role-catalog lane also declares its restrictions and keeps a role host store.
    interrupt.prepare = role.prepare
    pair.snap = role.snap
    pair.report("binary-identities", case=args.case, profile=role.PROFILE,
                sha256={key: fixture.digest(value) for key, value in vars(args).items()
                        if isinstance(value, Path)})
    workers = {"digest": args.digest, "verifier": args.verifier}
    with tempfile.TemporaryDirectory(prefix="psyche-role-interrupt-", dir="/tmp") as root:
        home = fixture.Home(Path(root).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running() as daemon:
            if args.case == "lost-ack":
                lost_ack(home, workers, lane)
            else:
                interrupt.qualify(home, daemon, workers, args.case, lane)


if __name__ == "__main__":
    main()
