"""Read receipts settled by a previous installed pair back, unchanged, on the current pair.

The installed binaries run unmodified and the runner grants nothing. macOS only. Pass the
previous pair's own digest and verifier workers.

1. The previous pair settles one single-digest and one original two-lane receipt.
2. With every process stopped, the home is copied as the matched pre-change backup.
3. The current Psyche, offline with fresh admission disabled, verifies both receipts from a
   copy of that backup. Its output must be byte-identical to the previous Psyche's.
4. The current pair starts on that copy, still with fresh admission disabled. It must return
   the same receipts, create no attempt and enter no worker. The same holds after a restart.
5. Rollback: the previous pair, on a fresh copy of the untouched backup, still serves both receipts.
"""

import argparse
import copy
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

import qualify_installed as fixture
import qualify_outcome as outcome
import qualify_pair as pair


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "previous-coven", "previous-psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    args = cli.parse_args()
    report = pair.report
    workers = {"digest": args.digest, "verifier": args.verifier}
    report("binary-identities",
           sha256={key: fixture.digest(value) for key, value in vars(args).items()})

    def raw_verify(home, path):
        reply = subprocess.run([home.psyche, "--config", home.cfg, "automation", "verify", "--receipt", path],
                               env=home.env, cwd=home.root, capture_output=True, timeout=45, check=False)
        fixture.require(reply.returncode == 0, f"verify exited {reply.returncode}")
        return reply.stdout

    def stores(root):
        return {str(path.relative_to(root)): hashlib.sha256(path.read_bytes()).hexdigest()
                for path in sorted(root.rglob("*.sqlite3*")) if path.is_file()}

    with tempfile.TemporaryDirectory(prefix="psyche-m5-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        prev = fixture.Home(root, args.previous_coven, args.previous_psyche)
        prev.setup()
        with prev.running():
            _, retained, verified = outcome.seed_predecessors(prev, workers)
            paths = {name: root / f"prior-{name}-receipt.json" for name in retained}
            before = {name: raw_verify(prev, path) for name, path in paths.items()}
            attempts = pair.count_attempts(prev)
        # Every process is stopped. This copy is never opened again except to be copied.
        backup = root.with_name("pre-change")
        shutil.copytree(root, backup)
        sealed = stores(backup)
        receipts = {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in paths.items()}
        report("pre-change-backup", attempts=attempts, stores=len(sealed), receipts=receipts,
               verifiedReceipts={name: value["receiptId"] for name, value in verified.items()})

        cur = copy.copy(prev)
        cur.coven, cur.psyche = args.coven, args.psyche

        @contextmanager
        def restored(home):
            # Keep the absolute paths the configs and attested integration name.
            live = root.with_name("retired-" + str(len(list(root.parent.glob("retired-*")))))
            root.rename(live)
            shutil.copytree(backup, root)
            pair.write_config(home, home.cfg, home.data, workers, False)
            fixture.write_private(home.bridge / "integration.json", json.dumps({
                "executable": str(home.psyche), "executableSha256": fixture.digest(home.psyche)}))
            yield

        def served(home, label):
            fixture.require(home.action(home.lookup)["receipt"] == retained["digest"],
                            f"{label}: the single-digest receipt changed")
            reopened = home.action(pair.command("reconcile", adoptionKey=pair.KEY))
            fixture.require(reopened["receipt"] == retained["pair"] and reopened.get("stop") is None,
                            f"{label}: the original pair receipt changed")
            fixture.require(pair.count_attempts(home) == attempts and home.count() == 1
                            and home.operator("pair-host-count")["counts"] == [1, 1],
                            f"{label}: an attempt was created or a worker entered")
            for name, path in paths.items():
                fixture.require(raw_verify(home, path) == before[name],
                                f"{label}: the {name} verification differs from the previous reader's bytes")

        with restored(cur):
            # Offline: no socket, fresh admission disabled.
            for name, path in paths.items():
                fixture.require(raw_verify(cur, path) == before[name],
                                f"offline current reader: the {name} verification bytes differ")
            fixture.require(cur.count() == 1 and cur.operator("pair-host-count")["counts"] == [1, 1],
                            "offline current reader changed an entry count")
            report("current-reader-offline", byteIdentical=sorted(paths), freshAdmission=False, entries=[1, 1])
            with cur.running():
                served(cur, "current pair")
            report("current-pair-serves-previous-receipts", attempts=attempts, entries=[1, 1],
                   freshAdmission=False)
            with cur.running():
                served(cur, "current pair after restart")
            report("verified-after-restart", attempts=attempts, entries=[1, 1], freshAdmission=False)

        fixture.require(stores(backup) == sealed, "the matched backup changed")
        with restored(prev):
            with prev.running():
                served(prev, "previous pair on the matched backup")
        report("rollback-on-matched-backup", attempts=attempts, entries=[1, 1],
               previousIssuer=fixture.digest(args.previous_coven),
               previousConsumer=fixture.digest(args.previous_psyche))


if __name__ == "__main__":
    main()
