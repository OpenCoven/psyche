#!/usr/bin/env bash
# Offline conformance only. Run from the reviewed repository root.
set -euo pipefail
umask 077
export CARGO_NET_OFFLINE=true
profile=$(cd "$(dirname "$0")" && pwd)
old=315b763d9fd86aaf94383158c8a4ae2fc9f80aaa
new=$(git rev-parse HEAD)
test "$new" != "$old"
test -z "$(git rev-parse --show-prefix)"
test "$#" = 1 && [[ "$1" = /* ]] || { echo "expected a fresh absolute output path" >&2; exit 2; }
mkdir -m 700 "$1"
out=$(cd "$1" && pwd -P)
mkdir "$out/private"
for rev in "$old" "$new"; do
    git log -1 --format='%H %T' "$rev" | tee -a "$out/revisions"
    export CARGO_TARGET_DIR="$out/target-$rev"
    dest="$out/src-$rev"
    mkdir "$dest"
    git archive "$rev" | tar -xf - -C "$dest"
    tests="$dest/crates/psyche-store/tests"
    awk '/^#\[test\]/{exit} {print}' "$tests/owner_decision.rs" >"$out/fixture-$rev"
    cat "$out/fixture-$rev" "$profile/history.rs" >"$tests/historical_local.rs"
    (cd "$dest"; cargo test --locked -p psyche-store \
        --features owner-decision-candidate,test-fault-injection \
        --test historical_local --no-run --message-format=json >"$out/$rev.jsonl")
    python3 -IB - "$out" "$rev" <<'PY'
import hashlib, json, shutil, sys
from pathlib import Path
out, rev = Path(sys.argv[1]), sys.argv[2]
with (out / (rev + ".jsonl")).open() as messages:
    exe, = (e["executable"] for e in map(json.loads, messages)
            if e.get("executable") and e["target"]["name"] == "historical_local")
binary = out / rev
shutil.copy2(exe, binary)
with (out / "SHA256SUMS").open("a") as sums:
    print(hashlib.sha256(binary.read_bytes()).hexdigest(), rev, sep="  ", file=sums)
PY
done
cmp "$out/fixture-$old" "$out/fixture-$new"
if cmp -s "$out/$old" "$out/$new"; then echo "identical binaries" >&2; exit 1; fi

run_history() {
    echo "$1 $2 $3"
    INTEROP_DB="$out/private/$2" INTEROP_MODE="$3" \
        "$out/$1" --exact cross_revision_records --nocapture >"$out/$1.$2.$3"
    grep -F 'test result: ok. 1 passed;' "$out/$1.$2.$3"
}

compare_reads() {
    grep '^history=' "$out/$1" >"$out/$1.history"
    grep '^history=' "$out/$2" >"$out/$2.history"
    cmp "$out/$1.history" "$out/$2.history"
}

run_history "$old" previous plain
run_history "$new" previous read
compare_reads "$old.previous.plain" "$new.previous.read"
run_history "$old" partial pending
run_history "$new" partial finish
run_history "$old" partial read
compare_reads "$new.partial.finish" "$old.partial.read"
run_history "$new" current plain
run_history "$old" current read
compare_reads "$new.current.plain" "$old.current.read"
run_history "$new" late delayed
run_history "$old" late stale
run_history "$new" late read
compare_reads "$new.late.delayed" "$new.late.read"
echo INTEROP_OK
