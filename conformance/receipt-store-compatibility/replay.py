"""Exercise installed readers on disposable copies of six pinned receipt stores."""

import argparse
from contextlib import closing
import gzip
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
PINS = {
    "lf-registration": "40851e6fb79b1811836a9cd227dab0ea8fd1b93108a0c88c58e2f6068431f947",
    "lf-verified": "64d144ce8d5dfecebbe8ad6167ee29b95db402b4adad48010d586c6e7f3d09b0",
    "lf-quarantined": "e68277bb1adb0032430940e5cae792b46e996c18bac2c630968573b5e6ce3783",
    "crlf-registration": "6fcb573bcf1d211394d53ca92309e22f8a7d8e718c3561a09aef50510267bfae",
    "crlf-verified": "d066def67d43b486a83e658ec2a2253ae14fd3c2e5a1d755099d66f060ce444a",
    "crlf-quarantined": "b41b1ce12bbeb3077116c81cc58e33c0014e33f654e850480b2d22d2bed278e1",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def configure(directory):
    directory.mkdir(mode=0o700)
    return write_config(directory, directory / "psyche.toml")


def write_config(directory, config):
    config.write_text('schema_version = "psyche.config.v1"\ndata_dir = ' + json.dumps(str(directory)) +
                      '\n[coven]\nrequired_api_version = "coven.daemon.v1"\nsocket = "unused"\n', encoding="utf-8")
    return config


def snapshot(source, destination):
    """Use the SQLite backup API so committed WAL frames travel with the checkpoint."""
    with destination.open("xb"):
        pass
    with closing(sqlite3.connect(source.resolve().as_uri() + "?mode=ro", uri=True)) as reader:
        with closing(sqlite3.connect(destination)) as writer:
            reader.backup(writer)


def restore(source, directory):
    cfg = configure(directory)
    snapshot(source, directory / "psyche.sqlite3")
    return cfg


def restore_for_reader(source, directory, reader, verification_id):
    # Verify the selected installation and registration on a disposable copy. Publish the
    # configuration last so an interrupted or refused restore never advertises an empty store.
    with tempfile.TemporaryDirectory(dir=directory.parent) as temp:
        stage = Path(temp)
        probe = restore(source, stage / "probe")
        result = subprocess.run([str(reader), "--config", str(probe), "verification", "show", verification_id],
                                capture_output=True, text=True, timeout=60)
        require(result.returncode == 0, f"restoration refused by the selected reader (exit {result.returncode})")
        require(json.loads(result.stdout)["verification_id"] == verification_id, "restored registration mismatch")
        ready = stage / "ready.sqlite3"
        snapshot(probe.parent / "psyche.sqlite3", ready)
        config = write_config(directory, stage / "ready.toml")
        directory.mkdir(mode=0o700)
        db = directory / "psyche.sqlite3"
        try:
            ready.rename(db)
            config.rename(directory / "psyche.toml")
        except OSError:
            db.unlink(missing_ok=True)
            directory.rmdir()
            raise
    return directory / "psyche.toml"


def logical_digest(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as conn:
        require(conn.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity failure")
        return hashlib.sha256("\n".join(conn.iterdump()).encode()).hexdigest()


def observe(executable, config, command, expected, compatible):
    vid = expected["summary"]["verification_id"]
    result = subprocess.run([str(executable), "--config", str(config), "verification", command, vid],
                            capture_output=True, text=True, timeout=60)
    if compatible:
        require(result.returncode == 0, f"{command} exited {result.returncode}: {result.stderr}")
        value = json.loads(result.stdout)
        require(value == (expected if command == "history" else expected["summary"]), "receipt state changed")
    else:
        require(result.returncode == 5 and not result.stdout and
                "stored database content failed integrity validation" in result.stderr,
                f"expected schema refusal from {executable}, got {result.returncode}: {result.stderr}")


def check_damaged(current, root, expected):
    # Only mutate copies of the authenticated, populated CRLF checkpoint.
    seed = root / "crlf-quarantined.sqlite3"
    table = "receipt_verification_observations_v1"
    changes = {
        "mixed-tables": ("UPDATE sqlite_schema SET sql=replace(sql,char(13)||char(10),char(10)) WHERE name=?", (table,)),
        "mixed-lines": ("UPDATE sqlite_schema SET sql=replace(sql,'('||char(13)||char(10),'('||char(10)) WHERE name=?", (table,)),
        "altered-constraint": ("UPDATE sqlite_schema SET sql=replace(sql,'sequence > 0','sequence >= 0') WHERE name=?", (table,)),
        "lost-observation": ("DELETE FROM receipt_verification_observations_v1 WHERE sequence=1", ()),
        "changed-receipt": ("UPDATE receipt_verification_observations_v1 SET receipt=x'00' WHERE sequence=2", ()),
    }
    for name, (query, parameters) in changes.items():
        config = restore(seed, root / name)
        db = config.parent / "psyche.sqlite3"
        with closing(sqlite3.connect(db)) as conn:
            with conn:
                conn.execute("PRAGMA writable_schema=ON")
                require(conn.execute(query, parameters).rowcount == 1, "control did not modify one row")
                conn.execute("PRAGMA writable_schema=OFF")
            conn.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        before = db.read_bytes()
        logical = logical_digest(db)
        for command in ("show", "history"):
            observe(current, config, command, expected, False)
        require(db.read_bytes() == before and logical_digest(db) == logical, f"refusal modified {name}")


def run(args):
    expected = json.loads((ROOT / "expected.json").read_bytes())
    earlier, current = args.earlier.resolve(), args.current.resolve()
    formats = {}
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        for name, pin in PINS.items():
            spelling, state = name.split("-")
            data = gzip.decompress((ROOT / "fixtures" / (name + ".sqlite3.gz")).read_bytes())
            require(hashlib.sha256(data).hexdigest() == pin, f"fixture digest changed: {name}")
            seed = root / (name + ".sqlite3")
            seed.write_bytes(data)
            compatible = spelling == args.earlier_format
            baseline = logical_digest(seed)
            for order in ("upgrade", "downgrade"):
                cfg = restore(seed, root / f"{name}-{order}")
                db = cfg.parent / "psyche.sqlite3"
                phases = [(earlier, compatible), (current, True)]
                if order == "downgrade":
                    phases.reverse()
                for exe, accepts in phases:
                    before = db.read_bytes()
                    # A new launcher process reopens the same checkpoint on each invocation.
                    for _ in range(2):
                        observe(exe, cfg, "show", expected[state], accepts)
                    if exe == current:
                        observe(exe, cfg, "history", expected[state], True)
                    require(logical_digest(db) == baseline, f"durable changes on {name}")
                    if not accepts:
                        require(db.read_bytes() == before, f"refusal modified {name}")

            if not compatible:
                refused = root / f"{name}-refused-restore"
                try:
                    restore_for_reader(seed, refused, earlier, expected[state]["summary"]["verification_id"])
                except ValueError as error:
                    require(str(error) == "restoration refused by the selected reader (exit 5)", "wrong restore refusal")
                else:
                    raise ValueError("incompatible backup was made available to the old reader")
                require(not refused.exists(), "refused restore left a destination")

            # Save the pre-upgrade checkpoint only after the old installation opens it.
            # Preserve the incompatible store separately when rolling the installation back.
            prior_name = f"{args.earlier_format}-{state}"
            prior_bytes = gzip.decompress((ROOT / "fixtures" / (prior_name + ".sqlite3.gz")).read_bytes())
            require(hashlib.sha256(prior_bytes).hexdigest() == PINS[prior_name], "pre-upgrade pin mismatch")
            prior = configure(root / f"{name}-prior")
            prior_db = prior.parent / "psyche.sqlite3"
            prior_db.write_bytes(prior_bytes)
            observe(earlier, prior, "show", expected[state], True)
            backup = root / f"{name}-backup.sqlite3"
            snapshot(prior_db, backup)
            recovered = restore_for_reader(backup, root / f"{name}-restore", earlier, expected[state]["summary"]["verification_id"])
            for _ in range(2):
                observe(earlier, recovered, "show", expected[state], True)
            require(logical_digest(recovered.parent / "psyche.sqlite3") == logical_digest(prior_db),
                    "rollback changed the pre-upgrade checkpoint")
            require(logical_digest(seed) == baseline, "rollback changed the separately retained store")
            formats[name] = {"source_sha256": pin, "logical_sha256": baseline, "earlier_exit": 0 if compatible else 5,
                             "current_exit": 0, "history": expected[state]}
        check_damaged(current, root, expected["quarantined"])
    return formats


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    test = commands.add_parser("replay")
    test.add_argument("--earlier", type=Path, required=True)
    test.add_argument("--earlier-format", choices=("lf", "crlf"), required=True)
    test.add_argument("--current", type=Path, required=True)
    recover = commands.add_parser("restore", help="restore a checkpoint into a fresh private directory")
    recover.add_argument("--checkpoint", type=Path, required=True)
    recover.add_argument("--into", type=Path, required=True)
    recover.add_argument("--reader", required=True, type=Path, help="installed launcher intended for the rollback")
    recover.add_argument("--verification-id", required=True, help="registration to reopen before publishing the copy")
    args = parser.parse_args()
    if args.command == "restore":
        print(restore_for_reader(args.checkpoint.resolve(strict=True), args.into.resolve(),
                                 args.reader.resolve(strict=True), args.verification_id))
    else:
        print(json.dumps(run(args), indent=2))


if __name__ == "__main__":
    main()
