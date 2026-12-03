"""Process, digest and packing helpers for unpublished native package rehearsals."""

import hashlib
import json
import os
import subprocess


NATIVE_TARGETS = {
    "darwin-arm64": "aarch64-apple-darwin",
    "darwin-x64": "x86_64-apple-darwin",
    "linux-arm64": "aarch64-unknown-linux-gnu",
    "linux-x64": "x86_64-unknown-linux-gnu",
    "win32-x64": "x86_64-pc-windows-msvc",
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def run(args, cwd, env, expected=0):
    command = list(map(str, args))
    if os.name == "nt" and command[0].endswith(".cmd"):
        command = [os.environ["COMSPEC"], "/d", "/c", *command]
    result = subprocess.run(
        command, cwd=cwd, env=env, capture_output=True, encoding="utf-8", errors="replace"
    )
    if result.returncode != expected:
        raise RuntimeError(
            f"{args[0]} {args[1]} exited {result.returncode}, expected {expected}\n"
            f"{result.stdout[-1200:]}\n{result.stderr[-2400:]}"
        )
    return result


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def pack(npm, directory, env):
    result = run([npm, "pack", "--json", "--offline", "--ignore-scripts"], directory, env)
    return directory / json.loads(result.stdout)[0]["filename"]
