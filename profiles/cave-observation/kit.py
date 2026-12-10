"""Build and qualify the experimental Cave observation profile kit.

    python3 profiles/cave-observation/kit.py build --source SHA --target TRIPLE --archive OUT.tar.gz
    python3 profiles/cave-observation/kit.py smoke --source SHA --target TRIPLE --archive OUT.tar.gz --sha256 PIN

`build` packages one native target from a clean checkout at SHA and then runs
`smoke`. `smoke` authenticates the archive against the pin before reading any
member, extracts it into a fresh directory and runs the consumer checks with
networking denied.
"""

import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PROFILE = "profiles/cave-observation"
FORMAT = "psyche.experimental.cave-observation.v1"
STATUS = "experimental-prerelease"
TARGETS = {"aarch64-apple-darwin", "x86_64-unknown-linux-gnu"}
VECTORS = "crates/psyche-core/tests/fixtures/vectors"
PROJECTION = "profiles/task-lane-projection/projection.v1.json"
PROJECTION_PROFILE = "psyche.experimental.task-lane-projection.v1"
RUNNER = "verify-cave-observation"
SIZE_LIMIT = 64 * 1024 * 1024
MEMBER_PATTERN = re.compile(r"^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)?$")

sys.path.insert(0, str(ROOT / PROFILE))
import make_denials  # noqa: E402  (same directory; supplies the reviewed selection)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_source(source):
    require(git("rev-parse", "HEAD").decode().strip() == source, "source commit does not match checkout")
    require(not git("status", "--porcelain", "--untracked-files=all"), "build requires a clean checkout")


def show(source, path):
    return git("show", f"{source}:{path}")


def cargo_home():
    return Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")


def refuse_cargo_config():
    """Cargo also reads config files from every ancestor directory and CARGO_HOME."""
    for base in [*(directory / ".cargo" for directory in [ROOT, *ROOT.parents]), cargo_home()]:
        for name in ("config", "config.toml"):
            require(not (base / name).exists(), f"refusing ambient cargo configuration {base / name}")


def build_environment(compiler):
    # Cargo accepts compiler, wrapper, flag, linker and profile selections from the
    # environment. Drop every one, then pin the probed compiler and remap build paths
    # so the binary carries no host-specific directory.
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("CARGO_", "RUSTC", "RUSTFLAGS", "RUSTDOC"))
           or k.upper() == "CARGO_HOME"}
    sysroot = subprocess.check_output([compiler, "--print", "sysroot"], cwd=ROOT, text=True).strip()
    remaps = [f"--remap-path-prefix={ROOT}=/psyche", f"--remap-path-prefix={cargo_home()}=/cargo",
              f"--remap-path-prefix={sysroot}=/rust"]
    env.update(RUSTC=compiler, CARGO_ENCODED_RUSTFLAGS="\x1f".join(remaps))
    return env


def build(args):
    verify_source(args.source)
    refuse_cargo_config()
    archive = args.archive.resolve()
    require(ROOT not in archive.parents, "write the archive outside the checkout")
    require(show(args.source, f"{PROFILE}/denials.json") == make_denials.render(),
            "denials.json is stale; run make_denials.py")
    pin = re.search(r'^channel = "([^"]+)"$', (ROOT / "rust-toolchain.toml").read_text(), re.M)[1]

    def pinned_tool(name):
        path = subprocess.check_output(["rustup", "which", "--toolchain", pin, name], cwd=ROOT, text=True).strip()
        require(Path(path).is_absolute() and Path(path).is_file(), f"missing pinned {name}")
        return path

    compiler, cargo_bin = pinned_tool("rustc"), pinned_tool("cargo")
    rustc = subprocess.check_output([compiler, "-vV"], cwd=ROOT, text=True)
    require(f"host: {args.target}" in rustc.splitlines(), "native Rust host differs from target")
    require(f"release: {pin}" in rustc.splitlines(), "rustc differs from workspace pin")
    cargo = subprocess.check_output([cargo_bin, "--version"], cwd=ROOT, text=True).strip()
    require(cargo.split()[1] == pin, "cargo differs from workspace pin")

    files = {"LICENSE": show(args.source, "LICENSE"),
             "README.md": show(args.source, f"{PROFILE}/CONSUMER.md"),
             "denials.json": show(args.source, f"{PROFILE}/denials.json"),
             "projection.v1.json": show(args.source, PROJECTION)}
    kinds = {}
    for kind in make_denials.SELECTED:
        vector, schema = f"vectors/psyche.{kind}.v1.json", f"schemas/psyche.{kind}.v1.schema.json"
        files[vector] = show(args.source, f"{VECTORS}/psyche.{kind}.v1.json")
        files[schema] = show(args.source, schema)
        kinds[kind] = {"class": "experimental", "vector": vector, "sha256": sha(files[vector]),
                       "schema": schema, "schema_sha256": sha(files[schema])}

    build_env = build_environment(compiler)
    runner = f"bin/{RUNNER}"
    with tempfile.TemporaryDirectory(prefix="cave-observation-build-") as tmp:
        subprocess.run([cargo_bin, "build", "--locked", "--release", "--target", args.target, "--target-dir", tmp,
                        "-p", "psyche-test-support", "--bin", RUNNER], cwd=ROOT, check=True, env=build_env)
        files[runner] = (Path(tmp) / args.target / "release" / RUNNER).read_bytes()
    verify_source(args.source)

    manifest = {
        "format": FORMAT, "status": STATUS, "repository": "OpenCoven/psyche",
        "source_commit": args.source, "target": args.target, "rustc": rustc.splitlines()[0],
        "cargo": cargo, "rust_channel": pin, "build_profile": "release", "cargo_locked": True,
        "cargo_lock_sha256": sha(show(args.source, "Cargo.lock")),
        "kinds": kinds,
        "projection": {"profile": PROJECTION_PROFILE, "path": "projection.v1.json",
                       "sha256": sha(files["projection.v1.json"])},
        "files": {name: sha(data) for name, data in files.items()},
    }
    files["manifest.json"] = (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode()
    with archive.open("xb") as out, gzip.GzipFile(filename="", fileobj=out, mode="wb", mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for name, data in sorted(files.items()):
                info = tarfile.TarInfo(name)
                info.mode = 0o755 if name == runner else 0o644
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
    digest = sha(archive.read_bytes())
    print(f"{digest}  {archive.name}", flush=True)
    return digest


def extract(data, dest, runner):
    seen = set()
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar:
            name = member.name
            parts = name.split("/")
            require(MEMBER_PATTERN.match(name) and not {".", ".."} & set(parts) and name.lower() not in seen,
                    f"unexpected or duplicate kit member {name!r}")
            require(member.isfile() and member.size <= SIZE_LIMIT, f"kit member {name!r} has invalid type or size")
            require(member.mode == (0o755 if name == runner else 0o644), f"invalid mode for {name!r}")
            seen.add(name.lower())
            path = dest / name
            require(not path.exists() and not path.is_symlink(), f"kit member {name!r} already extracted")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(tar.extractfile(member).read())
            path.chmod(member.mode)
    require(runner in seen and "manifest.json" in seen, "incomplete kit")


def offline(command, env):
    """Run COMMAND with networking denied. Both supported targets can isolate it."""
    system = os.uname().sysname
    if system == "Linux":
        wrapped = ["sudo", "-n", "unshare", "--net", "--", "setpriv", f"--reuid={os.getuid()}",
                   f"--regid={os.getgid()}", "--clear-groups", "env", "-i", *(f"{k}={v}" for k, v in env.items()),
                   *command]
        return subprocess.run(wrapped, capture_output=True, timeout=120)
    require(system == "Darwin", f"no network isolation for {system}")
    wrapped = ["sandbox-exec", "-p", "(version 1)(allow default)(deny network*)", *command]
    return subprocess.run(wrapped, env=env, capture_output=True, timeout=120)


def smoke(args, digest):
    data = args.archive.read_bytes()
    require(len(data) <= SIZE_LIMIT, "archive exceeds size limit")
    # Authenticate archive bytes against the independent pin before parsing any member.
    require(sha(data) == digest, "archive SHA-256 mismatch")
    runner = f"bin/{RUNNER}"
    env = {k: v for k, v in os.environ.items() if k.upper() in {"PATH", "TMPDIR"}}
    with tempfile.TemporaryDirectory(prefix="cave-observation-consumer-") as tmp:
        kit = Path(tmp) / "kit"
        extract(data, kit, runner)
        verifier = str(kit / runner)

        def profile(root, expected, source=args.source):
            run = offline([verifier, str(root), "--source", source, "--target", args.target], env)
            require(len(run.stdout) < 1024, f"unbounded report: {run.stdout[:1024]!r} {run.stderr[:512]!r}")
            report = json.loads(run.stdout)
            require(report["code"] == expected and report["redispatch"] is False and
                    (run.returncode == 0) == (expected == "profile_verified"),
                    f"profile: expected {expected}, got {run.returncode} {report}")
            print(json.dumps(report, sort_keys=True), flush=True)
            return report

        report = profile(kit, "profile_verified")
        require(report["vectors_verified"] == len(make_denials.SELECTED), "wrong vector count")
        require(report["outside_profile_verified"] == len(make_denials.OUTSIDE), "wrong outside-profile count")

        # Fail-closed controls on copies of the extracted kit.
        def control(name, mutate, expected):
            copy = Path(tmp) / name
            shutil.copytree(kit, copy)
            mutate(copy)
            profile(copy, expected)

        def set_format(root, value):
            manifest = json.loads((root / "manifest.json").read_bytes())
            manifest["format"] = value
            (root / "manifest.json").write_text(json.dumps(manifest))

        def append(root, name, extra):
            path = root / name
            path.write_bytes(path.read_bytes() + extra)

        control("tampered-vector", lambda r: append(r, "vectors/psyche.graph.v1.json", b" "),
                "member_digest_mismatch")
        control("tampered-schema", lambda r: append(r, "schemas/psyche.approval_response.v1.schema.json", b" "),
                "member_digest_mismatch")
        control("downgrade", lambda r: set_format(r, FORMAT[:-1] + "0"), "unsupported_profile_version")
        control("newer-major", lambda r: set_format(r, FORMAT[:-1] + "2"), "unsupported_profile_version")
        control("extra-member", lambda r: (r / "vectors/psyche.delegation.v1.json").write_bytes(b"{}"),
                "unexpected_member")
        control("missing-member", lambda r: (r / "projection.v1.json").unlink(), "missing_member")
        profile(kit, "provenance_mismatch", source="0" * 40)

        # Running the controls must not have changed the extracted kit.
        profile(kit, "profile_verified")
    print(f"{args.target} {args.source} verified archive {digest}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["build", "smoke"])
    parser.add_argument("--target", required=True, choices=sorted(TARGETS))
    parser.add_argument("--source", required=True, help="expected full producer commit")
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--sha256", help="independently pinned digest (required for smoke)")
    args = parser.parse_args()
    if not re.fullmatch("[0-9a-f]{40}", args.source):
        parser.error("expected a full source commit")
    if args.command == "smoke":
        if not re.fullmatch("[0-9a-f]{64}", args.sha256 or ""):
            parser.error("smoke requires a SHA-256 pin")
        smoke(args, args.sha256)
    else:
        if args.sha256:
            parser.error("supply --sha256 to smoke a previously built kit")
        smoke(args, build(args))


if __name__ == "__main__":
    main()
