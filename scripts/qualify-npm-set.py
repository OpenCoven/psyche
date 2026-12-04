#!/usr/bin/env python3
"""Assemble and replay unpublished, source-pinned native npm package sets."""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tarfile
import tempfile

from npm_package_tools import NATIVE_TARGETS, pack, require, run, sha256, write_json

PREVIOUS = "d5d5ed7c3077d70114504192d1512580bfde07d8"
WRAPPER = "@opencoven/psyche"
NPM = "npm.cmd" if os.name == "nt" else "npm"
LAUNCHER = "psyche.cmd" if os.name == "nt" else "psyche"


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def integrity(path):
    with path.open("rb") as file:
        digest = hashlib.file_digest(file, "sha512").digest()
    return "sha512-" + base64.b64encode(digest).decode("ascii")


def platform_key():
    return run(["node", "-p", "process.platform+'-'+process.arch"], Path.cwd(), os.environ).stdout.strip()


def read_companion(archive, key, version):
    platform, arch = key.split("-")
    binary = "psyche.exe" if platform == "win32" else "psyche"
    filename = "package/bin/" + binary
    with tarfile.open(archive, "r:gz") as tar:
        members = tar.getmembers()
        require(
            sorted(m.name for m in members) == sorted(["package/package.json", filename])
            and all(m.isfile() for m in members),
            f"unexpected tar members for {key}",
        )
        manifest = json.load(tar.extractfile("package/package.json"))
        require(
            manifest["name"] == WRAPPER + "-" + key
            and manifest["version"] == version
            and manifest["os"] == [platform]
            and manifest["cpu"] == [arch],
            f"companion package identity mismatch for {key}",
        )
        with tar.extractfile(filename) as file:
            return hashlib.file_digest(file, "sha256").hexdigest()


def assemble_set(inputs, label, checkout, expected_source, output):
    source = run(["git", "rev-parse", "HEAD"], checkout, os.environ).stdout.strip()
    require(source == expected_source, f"wrong {label} wrapper source")
    require(not run(["git", "status", "--porcelain"], checkout, os.environ).stdout, "dirty source checkout")
    paths = run(["git", "ls-files", "-z", "packages/psyche-npm"], checkout, os.environ).stdout.split("\0")
    output.mkdir(parents=True)
    tars = output / "packages"
    tars.mkdir()
    with tempfile.TemporaryDirectory() as temp:
        wrapper = Path(temp) / "wrapper"
        for name in filter(None, paths):
            path = Path(name).relative_to("packages/psyche-npm")
            target = wrapper / path
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(checkout / name, target)
        manifest = read_json(wrapper / "package.json")
        version = manifest["version"]
        require(manifest["name"] == WRAPPER, "unexpected wrapper package")
        checksums = manifest["psyche"]["checksums"]
        platform_dirs = {p.name.removeprefix("native-input-"): p for p in inputs.iterdir() if p.is_dir()}
        require(set(platform_dirs) == set(checksums), "missing or unexpected native inputs")
        require(
            manifest["optionalDependencies"] == {WRAPPER + "-" + k: version for k in checksums},
            "native dependency set or version differs from wrapper",
        )
        require(all(v == "0" * 64 for v in checksums.values()), "unexpected stock wrapper digests")
        deps = {}
        packages = {}
        for key, directory in sorted(platform_dirs.items()):
            retained = directory / label
            report = read_json(retained / "report.json")
            require(
                (report["source"], report["platform"], report["expected_platform"]) == (source, key, key),
                f"wrong {label} producer for {key}",
            )
            require(report["target"] == NATIVE_TARGETS[key], f"wrong Rust target for {key}")
            native = retained / "companion.tgz"
            require(
                sha256(native) == report["companion_sha256"], f"companion tarball digest mismatch for {key}"
            )
            measured = read_companion(native, key, version)
            require(measured == report["binary_sha256"], f"binary digest mismatch for {key}")
            checksums[key] = measured
            dest = tars / (key + ".tgz")
            shutil.copyfile(native, dest)
            deps[key] = {
                "target": NATIVE_TARGETS[key],
                "tarball_sha256": sha256(dest),
                "binary_sha256": measured,
            }
            platform, arch = key.split("-")
            packages["node_modules/" + WRAPPER + "-" + key] = {
                "version": version,
                "resolved": "file:packages/" + dest.name,
                "integrity": integrity(dest),
                "optional": True,
                "os": [platform],
                "cpu": [arch],
            }
        write_json(wrapper / "package.json", manifest)
        archive = tars / "wrapper.tgz"
        shutil.copyfile(pack(NPM, wrapper, os.environ), archive)
    direct = {WRAPPER: "file:packages/wrapper.tgz"}
    consumer = {"name": "psyche-offline-consumer", "private": True, "dependencies": direct}
    write_json(output / "package.json", consumer)
    packages[""] = {"name": consumer["name"], "dependencies": direct}
    packages["node_modules/" + WRAPPER] = {
        "version": version,
        "resolved": direct[WRAPPER],
        "integrity": integrity(archive),
        **{k: manifest[k] for k in ("license", "bin", "engines", "optionalDependencies")},
    }
    write_json(
        output / "package-lock.json",
        {"name": consumer["name"], "lockfileVersion": 3, "requires": True, "packages": packages},
    )
    write_json(
        output / "set.json",
        {
            "source": source,
            "requires_migration_replay": label == "current",
            "wrapper_sha256": sha256(archive),
            "lockfile_sha256": sha256(output / "package-lock.json"),
            "native": deps,
        },
    )


def install(directory, work, expected_source, wrong_integrity=False):
    key = platform_key()
    record = read_json(directory / "set.json")
    require(record["source"] == expected_source, "unexpected source in package set")
    require(sha256(directory / "package-lock.json") == record["lockfile_sha256"], "lockfile digest mismatch")
    require(
        read_json(directory / "package.json")["dependencies"] == {WRAPPER: "file:packages/wrapper.tgz"},
        "consumer must directly depend only on the wrapper",
    )
    require(sha256(directory / "packages/wrapper.tgz") == record["wrapper_sha256"], "wrapper digest mismatch")
    for target, data in record["native"].items():
        require(
            sha256(directory / "packages" / (target + ".tgz")) == data["tarball_sha256"],
            f"retained companion changed for {target}",
        )
    require(not work.is_relative_to(directory.resolve()), "consumer must be outside the package set")
    shutil.copytree(directory, work)
    lock = work / "package-lock.json"
    if wrong_integrity:
        content = read_json(lock)
        # A valid SRI for different bytes exercises npm's optional-dependency refusal.
        content["packages"]["node_modules/" + WRAPPER + "-" + key]["integrity"] = integrity(
            work / "packages/wrapper.tgz"
        )
        write_json(lock, content)
    before = sha256(lock)
    cache = work / "empty-cache"
    require(not cache.exists(), "consumer cache already exists")
    env = dict(
        os.environ,
        npm_config_cache=str(cache),
        npm_config_offline="true",
        npm_config_registry="http://127.0.0.1:9",
        npm_config_update_notifier="false",
        npm_config_audit="false",
        npm_config_fund="false",
    )
    run([NPM, "ci", "--offline"], work, env)
    require(sha256(lock) == before, "npm ci changed the lockfile")
    path = work / "node_modules/.bin" / LAUNCHER
    if wrong_integrity:
        require(
            not (work / "node_modules" / (WRAPPER + "-" + key)).exists(),
            "corrupt optional companion was installed",
        )
        failure = run([path, "--help"], work, env, expected=1)
        require(
            not failure.stdout and WRAPPER + "-" + key + " is not installed" in failure.stderr,
            "launcher did not identify the rejected companion",
        )
    else:
        installed = work / "node_modules/@opencoven"
        require(
            sorted(p.name for p in installed.iterdir()) == ["psyche", "psyche-" + key],
            "unexpected installed optional dependencies",
        )
        binary = installed / ("psyche-" + key) / "bin" / ("psyche.exe" if os.name == "nt" else "psyche")
        digest = sha256(binary)
        require(digest == record["native"][key]["binary_sha256"], "installed executable digest mismatch")
        actual = read_json(installed / "psyche/package.json")["psyche"]["checksums"]
        require(
            actual == {k: v["binary_sha256"] for k, v in record["native"].items()},
            "installed wrapper does not pin all measured binaries",
        )
        require("doctor" in run([path, "--help"], work, env).stdout, "installed launcher did not run")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    assemble = commands.add_parser("assemble")
    assemble.add_argument("--inputs", type=Path, required=True)
    assemble.add_argument("--current", type=Path, required=True)
    assemble.add_argument("--previous", type=Path, required=True)
    assemble.add_argument("--out", type=Path, required=True)
    standalone = commands.add_parser("install")
    standalone.add_argument("--set", type=Path, required=True)
    standalone.add_argument("--work", type=Path, required=True)
    replay = commands.add_parser("replay")
    replay.add_argument("--require-migration", action="store_true",
                        help="require the migrated checkpoint when qualifying a fresh package pair")
    replay.add_argument("--bundle", type=Path, required=True)
    replay.add_argument("--work", type=Path, required=True)
    replay.add_argument("--platform", required=True)
    for cmd in (assemble, standalone, replay):
        cmd.add_argument("--source", required=True)
    args = parser.parse_args()
    require(re.fullmatch("[0-9a-f]{40}", args.source), "expected full source SHA")
    if args.command == "assemble":
        require(args.source != PREVIOUS, "the rollback set must be a different source")
        assemble_set(args.inputs, "previous", args.previous, PREVIOUS, args.out / "previous")
        assemble_set(args.inputs, "current", args.current, args.source, args.out / "current")
    elif args.command == "install":
        install(args.set, args.work.resolve(), args.source)
    else:
        from npm_package_rollback import qualify

        key = platform_key()
        require(key == args.platform, "consumer host differs from expected target")
        work = args.work.resolve()
        work.mkdir(parents=True)
        earlier = install(args.bundle / "previous", work / "previous", PREVIOUS)
        current = install(args.bundle / "current", work / "current", args.source)
        install(args.bundle / "current", work / "wrong-integrity", args.source, wrong_integrity=True)
        outcome = qualify(earlier, current, (args.bundle / "rollback-fixtures").resolve(), work / "rollback")
        required = read_json(args.bundle / "current" / "set.json").get("requires_migration_replay", False)
        require(isinstance(required, bool), "invalid package migration replay declaration")
        if args.require_migration or required:
            require("migration" in outcome, "fresh package replay requires the v2 migration checkpoint")
        summary = {
            "platform": key,
            "node": run(["node", "-v"], work, os.environ).stdout.strip(),
            "npm": run([NPM, "-v"], work, os.environ).stdout.strip(),
            "sources": [PREVIOUS, args.source],
            "binaries": {
                label: read_json(args.bundle / label / "set.json")["native"][key]["binary_sha256"]
                for label in ("previous", "current")
            },
            "wrong_integrity": {"npm_ci": 0, "launcher": 1},
            "rollback": outcome,
        }
        write_json(work / "consumer-result.json", summary)
        print(json.dumps(summary, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, ValueError) as error:
        sys.exit(f"native package qualification: {error}")
