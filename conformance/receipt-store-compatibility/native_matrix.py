"""Qualify installed x64 receipt-store readers against the delivered package archive."""

import argparse
from contextlib import closing
import ctypes
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import runpy
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import zipfile

CHECKPOINT = "911b33e93cd3fb6a3d936abf6ebf79272f07409a"
PREVIOUS = "d5d5ed7c3077d70114504192d1512580bfde07d8"
HISTORICAL = "786076b22c6ccd648d920660c7c74ffb2d8126ad"
OLD_DIGEST = "a97c6942f1a25eebfa8b1413b86f6b0d922eb59b05760705a1ba8ca20d26c6d8"
PROFILE = Path("conformance/receipt-store-compatibility")
TARGETS = {"linux-x64": "x86_64-unknown-linux-gnu", "win32-x64": "x86_64-pc-windows-msvc"}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def execute(argv, cwd, expected=0):
    proc = subprocess.run(list(map(str, argv)), cwd=cwd, capture_output=True, text=True, timeout=1800)
    require(proc.returncode == expected, f"{Path(argv[0]).name} returned {proc.returncode}: {proc.stderr[-800:]}")
    return proc


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, sort_keys=True, indent=2)
        stream.write("\n")


def git(root, *args):
    return execute(["git", *args], root).stdout.strip()


def validate(pins, delivered, repair, repair_sha):
    fields = {"landed", "package_source", "previous", "archive_sha256", "artifact_id", "producer_run", "main_push_run"}
    require(set(pins) == fields, "unexpected or missing delivery pins")
    for k in ("landed", "package_source", "previous", "archive_sha256"):
        n = 64 if k == "archive_sha256" else 40
        require(type(pins[k]) is str and re.fullmatch(f"[a-f0-9]{{{n}}}", pins[k]), f"invalid {k}")
    for k in ("artifact_id", "producer_run", "main_push_run"):
        require(type(pins[k]) is int and pins[k] > 0, f"invalid {k}")
    require(pins["previous"] == PREVIOUS and pins["previous"] != pins["package_source"], "unexpected revision pair")
    require(git(delivered, "rev-parse", "HEAD") == pins["landed"], "incorrect delivered checkout")
    git(delivered, "merge-base", "--is-ancestor", pins["landed"], "refs/remotes/origin/main")
    require(git(delivered, "rev-parse", pins["package_source"] + "^{tree}") ==
            git(delivered, "rev-parse", "HEAD^{tree}"), "delivered tree differs from the package producer")
    require(re.fullmatch(r"[a-f0-9]{40}", repair_sha) and git(repair, "rev-parse", "HEAD") == repair_sha,
            "repair checkout differs from requested exact SHA")
    for root in (delivered, repair):
        require(not git(root, "status", "--porcelain", "--untracked-files=all"), "qualification requires clean checkouts")
    require(not git(repair, "diff", CHECKPOINT, "HEAD", "--", str(PROFILE / "fixtures"),
                    str(PROFILE / "expected.json"), str(PROFILE / "producer/historical.rs")),
            "historical qualification inputs differ from the signed checkpoint")


def native(key, repair):
    require(key in TARGETS, "unsupported qualification target")
    require(platform.machine().lower() in ("amd64", "x86_64"), "native x64 machine required")
    if key == "win32-x64":
        require(os.name == "nt", "Windows host required")
        process_machine = ctypes.c_ushort()
        native_machine = ctypes.c_ushort()
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.GetCurrentProcess.argtypes = []
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        machine_ptr = ctypes.POINTER(ctypes.c_ushort)
        kernel.IsWow64Process2.argtypes = [ctypes.c_void_p, machine_ptr, machine_ptr]
        kernel.IsWow64Process2.restype = ctypes.c_int
        if not kernel.IsWow64Process2(kernel.GetCurrentProcess(), ctypes.byref(process_machine),
                                      ctypes.byref(native_machine)):
            raise ctypes.WinError(ctypes.get_last_error())
        print(f"Windows machine types: process={process_machine.value:#06x} native={native_machine.value:#06x}", flush=True)
        require(native_machine.value == 0x8664 and process_machine.value == 0,
                "Windows host and Python must both be native x64")
    else:
        require(sys.platform == "linux", "Linux host required")
    require(execute(["node", "-p", "process.platform+'-'+process.arch"], repair).stdout.strip() == key,
            "Node platform differs from the runner")
    require("host: " + TARGETS[key] in execute(["rustc", "-vV"], repair).stdout.splitlines(),
            "Rust compiler host differs from the runner")


def check_archive_path(name):
    parts = name.rstrip("/").split("/")
    require(all(re.fullmatch(r"[a-zA-Z0-9_.-]+", s) and s not in (".", "..") for s in parts),
            "unexpected archive path")


def unpack(archive, expected, dest):
    require(digest(archive) == expected, "package archive digest differs")
    with zipfile.ZipFile(archive) as z:
        # ZipInfo.filename can normalize separators on the host. Validate the original member names.
        names = [member.orig_filename for member in z.infolist()]
        require(len(names) == len(set(names)), "duplicate archive member")
        for name in names:
            check_archive_path(name)
        z.extractall(dest)


def installed(base):
    return base / "node_modules/.bin" / ("psyche.cmd" if os.name == "nt" else "psyche")


def repair_package(repair, delivered, work, key, archives):
    report = json.loads(execute([sys.executable, delivered / "scripts/smoke-installed-npm.py",
                                "--source-root", repair, "--source", git(repair, "rev-parse", "HEAD"),
                                "--retain", work / "built"], work).stdout)
    require(report["platform"] == key and report["target"] == TARGETS[key], "repair smoke target mismatch")
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    companion = work / "built/companion.tgz"
    require(digest(companion) == report["companion_sha256"], "repair companion digest mismatch")
    wrapper = work / "repair-wrapper"
    shutil.copytree(repair / "packages/psyche-npm", wrapper)
    manifest = wrapper / "package.json"
    data = json.loads(manifest.read_bytes())
    data["psyche"]["checksums"][key] = report["binary_sha256"]
    # Match the package producer's serialization to reproduce its measured wrapper bytes.
    manifest.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    name = json.loads(execute([npm, "pack", "--json", "--offline", "--ignore-scripts", "--pack-destination", work], wrapper).stdout)[0]["filename"]
    require(digest(work / name) == report["measured_wrapper_sha256"], "repair wrapper does not reproduce smoke digest")
    install = work / "repair-install"
    install.mkdir()
    write(install / "package.json", {"private": True, "name": "repair-qualification"})
    execute([npm, "install", "--offline", "--ignore-scripts", "--omit=optional", "../" + name, "../built/companion.tgz"], install)
    pe = install / "node_modules/@opencoven" / ("psyche-" + key) / "bin" / ("psyche.exe" if os.name == "nt" else "psyche")
    require(digest(pe) == report["binary_sha256"], "reinstalled repair differs from smoke binary")
    execute([installed(install), "--help"], work)
    archives.mkdir()
    shutil.copyfile(work / name, archives / "wrapper.tgz")
    shutil.copyfile(companion, archives / "companion.tgz")
    write(archives / "smoke.json", report)
    return installed(install), report


def fixture_content(path):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        names = [r[0] for r in db.execute("select name from sqlite_schema where type='table' and name glob 'receipt_verification_*' order by name")]
        require(len(names) == 3, "three receipt tables required")
        definitions = db.execute("select name,sql from sqlite_schema where type='table' and name glob 'receipt_verification_*' order by name").fetchall()
        rows = {name: sorted(db.execute('select * from "' + name.replace('"', '""') + '"').fetchall(), key=repr) for name in names}
        return definitions, rows


def writer_paths(repair, work, fixed, api):
    profile = repair / PROFILE
    expected = json.loads((profile / "expected.json").read_bytes())
    golden = repair / "profiles/build-receipt-binding/golden"
    inputs = work / "writer-input"
    inputs.mkdir()
    shutil.copyfile(repair / "crates/psyche-coven/tests/fixtures/execution-request-launch.json", inputs / "request.json")
    for name in ("context.json", "allowed_signers", "receipt.json", "binding.json", "binding.sig"):
        shutil.copyfile(golden / name, inputs / name)
    tree = work / "witness-src"
    execute(["git", "-c", "core.autocrlf=false", "clone", "--no-local", "--quiet", repair, tree], work)
    require(git(tree, "rev-parse", "HEAD") == git(repair, "rev-parse", "HEAD"), "witness source drift")
    target = tree / "crates/psyche-store/src/bin/issue79_witness.rs"
    target.parent.mkdir(exist_ok=True)
    shutil.copyfile(profile / "producer/historical.rs", target)
    execute(["cargo", "build", "--locked", "-p", "psyche-store", "--bin", "issue79_witness",
             "--target-dir", work / "witness-target"], tree)
    writer = work / "witness-target/debug" / ("issue79_witness.exe" if os.name == "nt" else "issue79_witness")
    reports = {}
    crlf_registration = work / "crlf-registration.sqlite3"
    crlf_registration.write_bytes(gzip.decompress((profile / "fixtures/crlf-registration.sqlite3.gz").read_bytes()))
    for state, exp in expected.items():
        for form in ("lf", "crlf"):
            directory = work / ("written-" + form + "-" + state)
            if form == "lf":
                cfg = api["configure"](directory)
            else:
                cfg = api["restore"](crlf_registration, directory)
            execute([writer, directory, inputs, state], work)
            path = directory / "psyche.sqlite3"
            name = form + "-" + state
            seed = work / ("compare-" + name + ".sqlite3")
            seed.write_bytes(gzip.decompress((profile / "fixtures" / (name + ".sqlite3.gz")).read_bytes()))
            require(digest(seed) == api["PINS"][name], "unexpected witness comparison fixture")
            require(fixture_content(path) == fixture_content(seed), "written DDL or rows differ from canonical fixture")
            for _ in range(2):
                api["observe"](fixed, cfg, "history", exp, True)
            reports[name] = {"decision": exp["summary"]["code"], "observations": exp["summary"]["observation_count"],
                             "input": "fresh" if form == "lf" else "historical CRLF registration",
                             "stored_format": form, "store_sha256": digest(path)}
    vid = expected["registration"]["summary"]["verification_id"]
    cfg = api["configure"](work / "cli")
    args = [fixed, "--config", cfg, "verification"]
    submit = execute([*args, "submit", "--request", inputs / "request.json", "--context", inputs / "context.json",
                      "--allowed-signers", inputs / "allowed_signers"], work, expected=5 if os.name == "nt" else 0)
    if os.name == "nt":
        require("receipt verification input is unavailable on this platform" in submit.stderr, "wrong file-backed refusal")
        cfg = api["restore"](work / "written-lf-registration/psyche.sqlite3", work / "cli-registered")
        args = [fixed, "--config", cfg, "verification"]
    else:
        require(json.loads(submit.stdout) == expected["registration"]["summary"], "unexpected CLI registration")
    denial = json.loads(execute([*args, "supply", vid, "--verifier", work / "missing-verifier"], work, expected=5).stdout)
    require(denial["result"] == "denied" and denial["code"] == "verifier_unavailable" and denial["observation_count"] == 1,
            "CLI denial was not recorded exactly once")
    before = digest(cfg.parent / "psyche.sqlite3")
    retry = json.loads(execute([*args, "supply", vid, "--verifier", work / "missing-verifier"], work, expected=5).stdout)
    reopened = json.loads(execute([*args, "show", vid], work).stdout)
    require(retry == reopened == denial and digest(cfg.parent / "psyche.sqlite3") == before, "denial changed on retry or restart")
    return {"public_store_api_explicit_decisions": reports, "cli_file_submit_exit": submit.returncode,
            "cli_supply_exit": 5, "cli_retry_and_restart": denial}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("pins", "repair", "delivered", "archive", "historical", "out"):
        parser.add_argument("--" + arg, type=Path, required=arg != "historical")
    parser.add_argument("--repair-sha", required=True)
    parser.add_argument("--platform", choices=TARGETS, required=True)
    a = parser.parse_args()
    repair, delivered = a.repair.resolve(), a.delivered.resolve()
    native(a.platform, repair)
    pins = json.loads(a.pins.read_bytes())
    validate(pins, delivered, repair, a.repair_sha)
    require(os.name != "nt" or a.historical is not None, "Windows requires the historical CRLF archive")
    out = a.out.resolve()
    require(all(out != x and x not in out.parents for x in (repair, delivered)), "output must be outside the source trees")
    out.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="psyche79-") as temp:
        work = Path(temp).resolve()
        os.environ.update(PYTHONDONTWRITEBYTECODE="1", npm_config_cache=str(work / "cache"), npm_config_offline="true",
                          npm_config_registry="http://127.0.0.1:9", PSYCHE_EXPECTED_NPM_PLATFORM=a.platform)
        sources = [("lf", a.archive.resolve(), pins["archive_sha256"], pins["package_source"])]
        if os.name == "nt":
            sources.append(("crlf", a.historical, OLD_DIGEST, HISTORICAL))
        for form, archive, digest_pin, _ in sources:
            unpack(archive, digest_pin, work / form)
        fixed, smoke = repair_package(repair, delivered, work, a.platform, out / "repair-install")
        replay = repair / PROFILE / "replay.py"
        api = runpy.run_path(str(replay))
        result = {"repair_source": a.repair_sha, "historical_checkpoint": CHECKPOINT, "platform": a.platform, "host": platform.platform(), "pins": pins, "repair": smoke,
                  "replay_sha256": digest(replay), "readers": []}
        for form, _, digest_pin, current in sources:
            for revision, source in (("previous", PREVIOUS), ("current", current)):
                label = form + "-" + revision
                directory = work / form / revision
                dest = work / ("install-" + label)
                execute([sys.executable, delivered / "scripts/qualify-npm-set.py", "install",
                         "--source", source, "--set", directory, "--work", dest], work)
                report = json.loads(execute([sys.executable, replay, "replay", "--earlier", installed(dest),
                                            "--earlier-format", form, "--current", fixed], work).stdout)
                require(set(report) == set(api["PINS"]) and all(v["current_exit"] == 0 and
                        v["earlier_exit"] == (0 if name.startswith(form + "-") else 5) for name, v in report.items()),
                        "six-checkpoint acceptance or refusal mismatch")
                receipt = out / (label + ".json")
                write(receipt, report)
                meta = json.loads((directory / "set.json").read_bytes())
                result["readers"].append({"label": label, "source": source, "archive_sha256": digest_pin,
                                         "binary_sha256": meta["native"][a.platform]["binary_sha256"],
                                         "wrapper_sha256": meta["wrapper_sha256"], "replay_report_sha256": digest(receipt)})
        result["writers"] = writer_paths(repair, work, fixed, api)
        for root in (repair, delivered):
            require(not git(root, "status", "--porcelain", "--untracked-files=all"), "qualification dirtied source")
        write(out / "qualified.json", result)


if __name__ == "__main__":
    main()
