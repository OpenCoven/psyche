#!/usr/bin/env bash
# Replay the Familiar Contract authority fixtures from immutable Git objects.
set -euo pipefail
if [[ $# != 1 ]]; then
    echo "Usage: $0 /path/to/familiar-contract" >&2
    exit 2
fi
producer=93f486cf9e7b66f7f3a49131fbcfd003dd9da8ac
here=$(cd "$(dirname "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

GIT_NO_REPLACE_OBJECTS=1 git -C "$1" archive "$producer" -- package.json package-lock.json schemas validators tests/conformance/embodiment-bindings |
    tar -xf - -C "$scratch"
(cd "$scratch" && npm ci --offline --ignore-scripts --no-audit --no-fund)
node "$here/qualify.cjs" "$scratch"

test_name=identity_snapshot::delegated_familiar_snapshot_passes_schema_and_decoder
(cd "$here/../.." && cargo test --offline --locked -p psyche-core --test record_schemas "$test_name" -- --exact --format pretty --color never) |
    tee "$scratch/decoded.log"
grep -Fqx "test $test_name ... ok" "$scratch/decoded.log"
