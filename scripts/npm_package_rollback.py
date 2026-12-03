"""Exercise installed Psyche revisions against the same real receipt store."""

import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import sqlite3
import subprocess
import tarfile
import tempfile


# Original signed fixture kits retained by the Build consumer at c3ac7b715c.
KITS = {
    ("Linux", "x86_64"): "bdd7a63ce527df07982c0cda9084cf4744bcf11c66bc01fd2d8a1fe153fe405c",
    ("Darwin", "arm64"): "9256f1ff1b8a907d9f713d04c1eb984938ad843a5a766e283cf19760cb146d1a",
}
RECEIPT_SHA = "sha256:478f95fe977e50aaeaa22d450fd3e33cbf1a0a56526660b98331115fec257c24"


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def config_at(work):
    work.mkdir(mode=0o700)
    cfg = work / "psyche.toml"
    cfg.write_text('schema_version = "psyche.config.v1"\ndata_dir = ' + json.dumps(str(work)) +
                   '\n[coven]\nrequired_api_version = "coven.daemon.v1"\nsocket = ' +
                   json.dumps(str(work / "absent.sock")) + '\n', encoding="utf-8")
    return cfg


def run(launcher, cfg, *args, code=0):
    result = subprocess.run([str(launcher), "--config", str(cfg), "verification", *map(str, args)],
                            cwd=cfg.parent, capture_output=True, text=True, timeout=60)
    require(result.returncode == code, f"{args[0]}: expected {code}, got {result.returncode}: {result.stderr[-500:]}")
    return json.loads(result.stdout)


def read_db(db):
    require(db.is_file(), "receipt database missing")
    return sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)


def store_digest(db):
    with read_db(db) as conn:
        require(conn.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity check failed")
        return digest("\n".join(conn.iterdump()).encode())


def backup(db, destination):
    # Copy a consistent SQLite snapshot including committed WAL contents.
    with read_db(db) as source, sqlite3.connect(destination) as target:
        source.backup(target)


def check_history(history, count):
    entries = history["observations"]
    require(len(entries) == count and [row["sequence"] for row in entries] == list(range(1, count + 1)),
            "observation sequence changed")
    require(all(row["redispatch"] is False for row in entries), "observation permitted redispatch")


def check_view(view, count):
    require(view["original_receipt_digest"] == RECEIPT_SHA and view["original_result"] == "verified",
            "original receipt or decision changed")
    require(view["observation_count"] == count and view["quarantine_count"] == count - 1 and
            view["redispatch"] is False, "receipt counts or redispatch changed")
    require((view["result"], view["code"]) == (("verified", "binding_verified") if count == 1 else
            ("quarantine", "conflicting_evidence")), "unexpected receipt decision")


def seed(previous, current, kit_path, output):
    host = (platform.system(), platform.machine())
    require(host in KITS and digest(kit_path.read_bytes()) == KITS[host], "original pinned host kit required")
    output.mkdir(parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        root = Path(tmp).resolve()
        verifier = root / "verify-build-binding"
        names = ["request.json", "receipt.json", "binding.json", "binding.sig", "allowed_signers", "context.json"]
        with tarfile.open(kit_path, "r:gz") as kit:
            members = [(f"golden/{name}", root / name) for name in names] + [("bin/verify-build-binding", verifier)]
            for name, path in members:
                entry = kit.getmember(name)
                require(entry.isfile(), f"invalid pinned kit member {name}")
                path.write_bytes(kit.extractfile(entry).read())
        verifier.chmod(0o500)
        receipt = root / "receipt.json"
        require("sha256:" + digest(receipt.read_bytes()) == RECEIPT_SHA, "unexpected original fixture")
        cfg = config_at(root / "state")
        db = cfg.parent / "psyche.sqlite3"
        vid = run(previous, cfg, "submit", "--request", root / "request.json",
                  "--context", root / "context.json", "--allowed-signers", root / "allowed_signers")["verification_id"]
        supply = ["supply", vid, "--verifier", verifier, "--binding", root / "binding.json",
                  "--signature", root / "binding.sig", "--receipt"]
        accepted = run(previous, cfg, *supply, receipt)
        check_view(accepted, 1)
        before_upgrade = store_digest(db)
        require(run(current, cfg, "show", vid) == accepted, "upgrade changed verified receipt")
        check_history(run(current, cfg, "history", vid), 1)
        require(store_digest(db) == before_upgrade, "upgrade rewrote accepted evidence")
        backup(db, output / "verified.sqlite3")

        changed = root / "conflicting-receipt"
        changed.write_bytes(receipt.read_bytes() + b"\n")
        conflict = run(current, cfg, *supply, changed, code=5)
        check_view(conflict, 2)
        before_rollback = store_digest(db)
        require(run(previous, cfg, "show", vid) == conflict, "older CLI lost quarantined evidence")
        history = run(current, cfg, "history", vid)
        check_history(history, 2)
        require(run(current, cfg, "show", vid) == conflict and store_digest(db) == before_rollback,
                "restoration rewrote the database")
        backup(db, output / "quarantined.sqlite3")
        metadata = {
            "writer_os": host[0], "writer_arch": host[1], "verification_id": vid,
            "verified": accepted, "quarantined": conflict, "receipt_sha256": RECEIPT_SHA,
            "database_sha256": {name: digest((output / f"{name}.sqlite3").read_bytes())
                                for name in ("verified", "quarantined")},
        }
        (output / "seed.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
        return metadata


def qualify(previous_launcher, current_launcher, seed_dir, work):
    """Read the writer's two checkpoints, each through upgrade, restart, downgrade and restore."""
    seed_dir = Path(seed_dir).resolve()
    work = Path(work).resolve()
    work.mkdir(parents=True)
    metadata = json.loads((seed_dir / "seed.json").read_bytes())
    vid = metadata["verification_id"]
    results = {}
    for name, count in (("verified", 1), ("quarantined", 2)):
        cfg = config_at(work / name)
        source = seed_dir / f"{name}.sqlite3"
        require(digest(source.read_bytes()) == metadata["database_sha256"][name], "seed database digest mismatch")
        db = cfg.parent / "psyche.sqlite3"
        shutil.copyfile(source, db)
        baseline = store_digest(db)
        expected = metadata[name]
        check_view(expected, count)
        for launcher in (previous_launcher, current_launcher, current_launcher, previous_launcher, current_launcher):
            require(run(launcher, cfg, "show", vid) == expected, f"{name}: reopened view changed")
            require(store_digest(db) == baseline, f"{name}: persisted evidence changed")
        history = run(current_launcher, cfg, "history", vid)
        check_history(history, count)
        require(store_digest(db) == baseline, "history read modified the database")
        results[name] = {"observations": count, "quarantine": expected["quarantine_count"],
                         "receipt_sha256": expected["original_receipt_digest"],
                         "redispatch": expected["redispatch"], "logical_sha256": baseline}
    return {"host": platform.system(), "arch": platform.machine(), "writer_os": metadata["writer_os"],
            "writer_arch": metadata["writer_arch"], "sequence": ["previous", "current", "current", "previous", "current"],
            "checkpoints": results}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_subparsers(dest="command", required=True).add_parser("seed")
    for arg in ("launcher", "current-launcher", "kit", "out"):
        action.add_argument("--" + arg, type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(seed(args.launcher.absolute(), args.current_launcher.absolute(),
                          args.kit.resolve(), args.out.resolve()), indent=2))
