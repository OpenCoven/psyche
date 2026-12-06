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


def invoke(launcher, cfg, *args):
    return subprocess.run([str(launcher), "--config", str(cfg), "verification", *map(str, args)],
                          cwd=cfg.parent, capture_output=True, text=True, timeout=60)


def run(launcher, cfg, *args, code=0):
    result = invoke(launcher, cfg, *args)
    require(result.returncode == code, f"{args[0]}: expected {code}, got {result.returncode}: {result.stderr[-500:]}")
    return json.loads(result.stdout)


def read_db(db):
    require(db.is_file(), "receipt database missing")
    return sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)


def store_digest(db):
    with read_db(db) as conn:
        require(conn.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity check failed")
        return digest("\n".join(conn.iterdump()).encode())


def checkpoint_state(db):
    # Committed WAL writes can leave the database file unchanged. A logical SQL dump
    # includes those writes but omits user_version, so check all three values.
    with read_db(db) as conn:
        version = conn.execute("PRAGMA user_version").fetchone()[0]
    return {"file_sha256": digest(db.read_bytes()), "user_version": version, "logical_sha256": store_digest(db)}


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
        before_upgrade = checkpoint_state(db)
        require(run(current, cfg, "show", vid) == accepted, "upgrade changed verified receipt")
        require(checkpoint_state(db) == before_upgrade, "upgrade rewrote accepted evidence")
        check_history(run(current, cfg, "history", vid), 1)
        require(checkpoint_state(db) == before_upgrade, "history read rewrote accepted evidence")
        backup(db, output / "verified.sqlite3")

        changed = root / "conflicting-receipt"
        changed.write_bytes(receipt.read_bytes() + b"\n")
        conflict = run(current, cfg, *supply, changed, code=5)
        check_view(conflict, 2)
        check_history(run(current, cfg, "history", vid), 2)
        backup(db, output / "migrated-quarantined.sqlite3")

        # Retain the same two observations on v1 for compatible-reader cold replay.
        previous_cfg = config_at(root / "previous")
        previous_db = previous_cfg.parent / "psyche.sqlite3"
        shutil.copyfile(output / "verified.sqlite3", previous_db)
        require(run(previous, previous_cfg, *supply, changed, code=5) == conflict,
                "the v1 and v2 writers disagreed on the conflicting receipt")
        backup(previous_db, output / "quarantined.sqlite3")
        metadata = {
            "fixture_version": 2,
            "writer_os": host[0], "writer_arch": host[1], "verification_id": vid,
            "verified": accepted, "quarantined": conflict, "receipt_sha256": RECEIPT_SHA,
            "database_sha256": {name: digest((output / f"{name}.sqlite3").read_bytes())
                                for name in ("verified", "quarantined", "migrated-quarantined")},
        }
        (output / "seed.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
        return metadata


def restore_checkpoint(seed_dir, name, hashes, cfg, version):
    source = seed_dir / f"{name}.sqlite3"
    require(digest(source.read_bytes()) == hashes[name], f"{name}: seed database digest mismatch")
    db = cfg.parent / "psyche.sqlite3"
    shutil.copyfile(source, db)
    with read_db(db) as conn:
        require(conn.execute("PRAGMA user_version").fetchone() == (version,), f"{name}: wrong store version")
    return db


def qualify_migration(previous, current, seed_dir, work, metadata):
    vid = metadata["verification_id"]
    cfg = config_at(work / "migrated")
    hashes = metadata["database_sha256"]
    db = restore_checkpoint(seed_dir, "migrated-quarantined", hashes, cfg, 2)
    baseline = checkpoint_state(db)
    refused = invoke(previous, cfg, "show", vid)
    require(refused.returncode == 5 and not refused.stdout and
            refused.stderr.strip() == "unsupported database version 2; maximum supported version is 1",
            "the v1 reader must refuse the migrated checkpoint with the schema-version error")
    require(checkpoint_state(db) == baseline, "the v1 refusal changed the migrated checkpoint")

    restored_cfg = config_at(work / "restored-v1")
    restored = restore_checkpoint(seed_dir, "verified", hashes, restored_cfg, 1)
    restored_state = checkpoint_state(restored)
    require(run(previous, restored_cfg, "show", vid) == metadata["verified"],
            "restoring the pre-migration backup lost the original receipt")
    require(checkpoint_state(restored) == restored_state, "the old reader rewrote the restored backup")
    require(run(current, cfg, "show", vid) == metadata["quarantined"], "the v2 reader lost quarantined evidence")
    check_history(run(current, cfg, "history", vid), 2)
    require(checkpoint_state(db) == baseline, "reopening the migrated checkpoint changed its evidence")
    return {"old_reader_exit": refused.returncode, "restored_backup": "verified",
            "restored_sha256": hashes["verified"], "quarantined_logical_sha256": baseline["logical_sha256"],
            "redispatch": metadata["quarantined"]["redispatch"]}


def qualify(previous_launcher, current_launcher, seed_dir, work):
    """Replay both v1 checkpoints and exercise backup-based rollback for a v2 writer."""
    seed_dir = Path(seed_dir).resolve()
    work = Path(work).resolve()
    work.mkdir(parents=True)
    metadata = json.loads((seed_dir / "seed.json").read_bytes())
    version = metadata.get("fixture_version", 1)
    require(type(version) is int and version in (1, 2), "unsupported rollback fixture version")
    names = {"verified", "quarantined"}
    if version == 2:
        names.add("migrated-quarantined")
    require(set(metadata["database_sha256"]) == names, "unexpected rollback checkpoint inventory")
    require({path.stem for path in seed_dir.glob("*.sqlite3")} == names, "rollback checkpoint files differ")
    vid = metadata["verification_id"]
    results = {}
    for name, count in (("verified", 1), ("quarantined", 2)):
        cfg = config_at(work / name)
        db = restore_checkpoint(seed_dir, name, metadata["database_sha256"], cfg, 1)
        baseline = checkpoint_state(db)
        expected = metadata[name]
        check_view(expected, count)
        for launcher in (previous_launcher, current_launcher, current_launcher, previous_launcher, current_launcher):
            require(run(launcher, cfg, "show", vid) == expected, f"{name}: reopened view changed")
            require(checkpoint_state(db) == baseline, f"{name}: persisted evidence changed")
        history = run(current_launcher, cfg, "history", vid)
        check_history(history, count)
        require(checkpoint_state(db) == baseline, "history read modified the database")
        results[name] = {"observations": count, "quarantine": expected["quarantine_count"],
                         "receipt_sha256": expected["original_receipt_digest"],
                         "redispatch": expected["redispatch"], "logical_sha256": baseline["logical_sha256"]}
    report = {"host": platform.system(), "arch": platform.machine(), "writer_os": metadata["writer_os"],
              "writer_arch": metadata["writer_arch"], "sequence": ["previous", "current", "current", "previous", "current"],
              "checkpoints": results}
    if version == 2:
        report["migration"] = qualify_migration(previous_launcher, current_launcher, seed_dir, work, metadata)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_subparsers(dest="command", required=True).add_parser("seed")
    for arg in ("launcher", "current-launcher", "kit", "out"):
        action.add_argument("--" + arg, type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(seed(args.launcher.absolute(), args.current_launcher.absolute(),
                          args.kit.resolve(), args.out.resolve()), indent=2))
