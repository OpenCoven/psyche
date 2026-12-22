#!/usr/bin/env bash
# Compose pinned draft sources in a new external directory for local testing.
set -euo pipefail
umask 077
export GIT_NO_REPLACE_OBJECTS=1
base=1e9a9190f6e881672ee34c1fab393788a1f9aac8
placement=1953bd1ea25647817ba04e2544ba90f6e191ee7d
history=10fd7f73cfa3ec5c90a5db5fc987ad415ded0b3a
repair=8193e88650a44a2487f759072a6d9bc3d2e02486
overlap=crates/psyche-coven/tests/role_review_packet.rs
repo=$(git rev-parse --show-toplevel)
dest=${1:?provide a new absolute directory outside the repository}
[[ "$dest" == /* && "$dest" != "$repo"/* ]]
mkdir "$dest"
cd "$dest"
git -C "$repo" archive "$placement" | tar -xf -
git -C "$repo" diff --no-ext-diff --no-textconv "$base" "$history" -- crates profiles/authenticated-automation |
  git apply --exclude="$overlap" -
# Both drafts append a test at EOF. Check the unmodified prefix before appending.
python3 -IB - "$repo" "$base" "$history" "$overlap" <<'PY'
import subprocess, sys
from pathlib import Path
_, repo, base, history, path = sys.argv
def blob(commit):
    return subprocess.check_output(["git", "-C", repo, "show", commit + ":" + path])
original, change = blob(base), blob(history)
if not change.startswith(original) or not Path(path).read_bytes().startswith(original):
    raise SystemExit("unexpected overlapping test change")
with open(path, "ab") as output:
    output.write(change[len(original):])
PY
git -C "$repo" diff --no-ext-diff --no-textconv "$base" "$repair" -- crates profiles/repair .gitattributes |
  git apply -
export CARGO_TARGET_DIR="$dest/target"
cargo build --locked --offline --workspace --bins
cargo test --locked --offline -p psyche-coven --test role_review_packet
cargo test --locked --offline -p psyche-cli --test repair
