# From a verified placement receipt to a checked measurement

This #213 qualification runs the installed, disposable v3 pair, reopens the original settled receipt after restart and matched restoration, and measures the exact proposed interval control in a separate process. Every run must end with either `verification_failed` or `independent_review_required`. Both leave the repair indeterminate. No worker receives new permissions.

## Reproduce on an isolated macOS development host

Use local Git objects for Psyche #205 at `1953bd1ea25647817ba04e2544ba90f6e191ee7d`, #215 at `10fd7f73cfa3ec5c90a5db5fc987ad415ded0b3a` and #216 at `8193e88650a44a2487f759072a6d9bc3d2e02486`. Use the repository Rust toolchain and cached dependencies, Node 20 or newer and Python 3.11 or newer. Run from the root with a fresh private absolute directory in OUT. The assembler preserves both tests appended at the same location. It changes no branch and requires no merge.

```sh
p=profiles/repair-provenance
node --test "$p/test.mjs"
bash "$p/assemble.sh" "$OUT/source"
mkdir -m 700 "$OUT/bin"
cp "$OUT/source/target/debug/"{psyche,psyche-implementer-worker,psyche-reviewer-worker} "$OUT/bin/"
```

Supply the independently qualified Coven #2230 executable built from `d9ff4a861d35de97376d81721c9e4a7176cb1749` as OUT/bin/coven. Use the matching private archive and `cargo build --offline --locked -p coven-cli --bin coven` for that candidate. From trusted build evidence provide PINS as an external JSON object with exactly six lowercase SHA-256 hex strings under `coven`, `psyche`, `implementer`, `reviewer`, `node` and `python`. Pin the actual resolved interpreters. Never accept pins from submitted artifacts. These inputs are trusted test binaries and immutable source controls only.

```sh
python3 -I -B -S "$p/qualify.py" "$OUT/bin" "$PINS" "$OUT/run" > "$OUT/observations.jsonl"
python3 -I -B -S "$p/check_recovery.py" "$OUT/bin/psyche" "$OUT/run"
```

Retain each successful measurement tip from the original controller output independently of its store. Reconstruct with `python3 -I -B -S "$p/replay.py" "$OUT/bin/psyche" "$OUT/run/0" "$TIP"`. Select the trusted installed reader explicitly. Replay imports only four signed observations into a fresh temporary cache, disables recording and inspects the exact tip. It never calls the producer, worker or measurement procedure. A missing event or mismatched origin returns exit 5 and `unverified`. The test helper uses current summaries to exercise corruption cases. Those summaries cannot establish trusted recency.

## Evidence and authority

The installed producer authenticates placement and the original lookup. The existing reader verifies receipt, worker bindings and proposal. Its complete projection, including both assignments, original execution, attempt and receipt IDs, is committed alongside packet and receipt digests, host pins and supervisor code digest. The harness preserves that origin explicitly. Fresh qualification IDs and disposable signing keys have no authority over original records. A second projection keeps the signed placement digest and implementer assignment, commits the original execution and attempt, and retains the verifier reservation and measurement using #216. The original deterministic decision remains historical evidence only.

The supervisor generates a one-use key in a child process. It checks pinned interpreter and control bytes, accepts one reservation and signs its own measurement. The verifier receives a closed variant selected by exact digest. It runs isolated Python with no inherited environment, a 15-second subprocess timeout and bounded output. Rust reconstructs the trace and failure count before retention. Test the wrong replacement first, then two clean correct runs under different placements. Expect 882, zero and zero failures over 9,283 comparisons each.

The controller, local operating system, immutable tools and integrity of the build and capture environment are trust assumptions. This tests a process boundary. There is no independent host enrollment, remote attestation, sandbox certification or external issuer endorsement of the measurement. The offline replay verifies the signed qualification chain and externally pinned origin commitment. It does not repeat the original live issuer verification. A missing response leaves any surviving effect indeterminate. Preserve the original evidence and obtain host disposition and an applicable fence before considering any new attempt. Never resume an incomplete directory by executing the verifier again.

## Activation decision

Protected owners must separately approve an authenticated issuer mapping to the real mission, assignment and exact project, trusted supervisor enrollment and containment, revocation and host fencing, a distinct eligible reviewer with read-only access to the exact proposal and report, and independent acceptance and application decisions. Keep Supreme excluded. No activation follows from this kit. Roll back by discontinuing the qualification command and retaining the signed observations, pinned readers and external tips. Existing schemas, live configuration and grant ceilings are unchanged.
