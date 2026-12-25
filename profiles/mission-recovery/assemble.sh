#!/usr/bin/env bash
# Run at the Phase 4 source root with all four immutable draft commits available.
set -euo pipefail
umask 077
export GIT_NO_REPLACE_OBJECTS=1
base=1e9a9190f6e881672ee34c1fab393788a1f9aac8
history=86deba834192f8bf5cac93c4487036cb2bec56d1
out=${1:?new absolute directory outside this checkout}
[[ "$out" == /* && "$out" != "$PWD"/* && ! -e "$out" ]]
mkdir "$out"
git archive "$history" profiles/repair-provenance | tar -C "$out" -xf -
bash "$out/profiles/repair-provenance/assemble.sh" "$out/source"
# Check the exact diff against the composed tree, including context shared with #205.
git diff --no-ext-diff --no-textconv "$base" HEAD -- crates/psyche-store/src/{automation,automation/lane,automation/role,lib}.rs crates/psyche-store/tests/automation_lane.rs crates/psyche-runtime/src/automation{.rs,/mission.rs} crates/psyche-runtime/tests/mission.rs |
  (cd "$out/source" && git apply -)
examples=crates/psyche-runtime/examples
mkdir -p "$out/source/$examples/measurement"
git show HEAD:profiles/mission-recovery/inspect.rs > "$out/source/$examples/inspect_mission.rs"
git show HEAD:profiles/mission-recovery/measurement.rs > "$out/source/$examples/measurement/mod.rs"
cd "$out/source"
export CARGO_TARGET_DIR="$PWD/target"
cargo test --locked --offline -p psyche-store --test automation_lane --test automation_role
cargo test --locked --offline -p psyche-runtime --test mission
cargo test --locked --offline -p psyche-runtime --example inspect_mission
cargo clippy --locked --offline -p psyche-runtime --example inspect_mission -- -D warnings
cargo build --locked --offline -p psyche-runtime --example inspect_mission
