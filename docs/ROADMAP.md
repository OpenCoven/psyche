# Psyche roadmap

## 2026-12-12 working-role canary on the merged pair

Phase 3 of [#157](https://github.com/OpenCoven/psyche/issues/157) ran against the merged heads of both repositories, Coven `758aa1195a45a7a9c2e97c896dddfc30dcfd4afd` (OpenCoven/coven#1999) and Psyche main `d1114141815f1fb4d6ffedca282bf21af34a962a` (#166). Each was rebuilt from `git archive` of its commit with its pinned Rust toolchain. The binaries ran unmodified on macOS arm64. The profile is `coven.psyche.role-catalog.v2`: an `implementer` proposes and a `reviewer` on a different enrolled worker reviews that proposal.

Every case recomputed the whole aggregate from the signed packet and the catalog v2 pins: the admitted set `sha256:7d746452189966f7a97ece08e05d204c4df0d3553bea300338d5ab14484594cc`, both assignment digests, both lane frames and the outcome. Each also required the two signed workers to differ in ID and executable, and the lane ledger to name two different workers on the one attempt.

| Case | Execution and original attempt | Observed |
| --- | --- | --- |
| Approved proposal | `psyche-execution:01M9MSAZKFVKVA4FK2MKHT00K6`, `attempt-run-ee0ab64d0a574d2cb36a57183f9718ef-1` | The host advertised worker admission and catalog v2. Both lanes entered once on one attempt. The implementer's result with no review, with itself twice, as a self-approval and with the opposite verdict was each refused at settlement with `ADOPTION_REPLAY_MISMATCH` (HTTP 409) and left no receipt. The honest aggregate settled as `succeeded`, and receipt `receipt-446dc8a017c2415e942d599cd3ba594b` verified. After restart with fresh admission disabled the result, receipt, entries `[1, 1]` and lane rows were unchanged. |
| Rejected proposal | `psyche-execution:01M9MSB9SJWP95D80A5EDQPXNS`, `attempt-run-4054fa52ec7f41098afe79cbedc6939b-1` | An empty proposal. The aggregate was `failed` and named the reviewer. The same four forgeries were refused, including one that presented an approval. Receipt `receipt-ed357a8a082e4a19a81d8ca1128cea39` settled with one partial failure, step `reviewer`, reason `review_rejected`, and verified after restart. |
| Refusals, then the honest enrollment | `psyche-execution:01M9MSBW6ST3BGFRCX69WDARRG`, `attempt-run-4e3c3ae756144710951d6ba3a948749a-1` | Eight refusals, in the table below, each left no attempt and no role or lane store. The same home then ran the honest enrollment to receipt `receipt-a25865667833439e91b528aa7231ccb9`, with the four forgeries refused again. |
| Lost dispatch acknowledgement | `psyche-execution:01M9MSC8YY2A605HP55WVBFRGP`, `attempt-run-45f82846c23447f48c9ab05dc1e837e3-1` | Both lanes committed and the reply was never read. After restart with fresh admission disabled, reconcile reported `result_available` on the original execution and attempt. The recomputed assignments matched the retained ones, and the lane rows were byte-identical. The result settled once as receipt `receipt-c38d7a63e6d647f69cd1ad5c6404ea9b`, which verified after a second restart and a complete restore of the three stores. |
| Previous pair's catalog v1 receipt | previous-pair receipt file `3d1e233c6496d6824e2f275adb2fb5fbfc517d6839f140a634357800cf108efb` (SHA-256) | The previous pair settled one `coven.psyche.role-catalog.v1` receipt on one attempt, and the stopped home was copied. On a copy, the merged Psyche, which also enrolled the working roles, verified it offline with fresh admission disabled. Its output equalled the previous Psyche's byte for byte (SHA-256 `f03c8a09d8da9e639d167eda0cbc306fce0b9b28399932b30ff7a9fdcc886775`). The merged pair then served the receipt with no new attempt, catalog v1 entries `[1, 1]` and no working-role entry, also after restart. The backup's 10 store files were unchanged, and the previous pair still served the receipt from a fresh copy. |

| Refused | Surface | Consumer | Producer |
| --- | --- | --- | --- |
| Widened grant | A definition that asks for `artifact.write` as well as `analysis.read` | | `VALIDATION_FAILED` (400) |
| Unknown role | A definition restriction for a role outside catalog v2 | | `VALIDATION_FAILED` (400) |
| Self-review | One worker ID in both roles | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |
| Self-review | One executable in both roles | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |
| Self-review | The implementer role twice | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |
| Unknown role | An enrolled role outside catalog v2 | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |
| Unknown role | A catalog v1 role | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |
| Widened grant | A reviewer enrollment that carries its own grant | `trust_unavailable`, exit 5 | `CAPABILITY_UNSUPPORTED` (422) |

The previous pair is the last head of each repository before any catalog v2 change: Coven `5c2766e414a9091608933af39d1534710fa39db5` and Psyche `8105c80c0ce8a57cfad936cf03a6a9b6727ac697` (#158).

Not covered on the installed pair:
- The signed-packet forms of the three refusals (`grant_denied`) need a producer key. `crates/psyche-cli/tests/automation.rs` :: `a_self_review_an_unknown_role_and_a_widened_grant_enter_no_lane` covers them.
- A kill between a lane's terminal commit and its read-back. This runner has no way to hold that point with unmodified binaries, as for the role-catalog pair. The lost acknowledgement is the recovery case for a committed result, and the lane-claim crash cases in `crates/psyche-store/tests/crash.rs` cover the store. A second session held the lane database with a competing writer and observed both sides of the reviewer's result commit on the same pair. [Commit boundary](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7649714510)
- An owner stop between the two lanes. Coven's test `a_stop_between_the_working_lanes_withholds_the_reviewer` covers it at the producer.

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Merged Coven | `758aa1195a45a7a9c2e97c896dddfc30dcfd4afd` | `bce31d224ea3b52b20d64b462bcf85a42987389c5ca08675cb1d18ba4e26d8db` |
| Merged Psyche | `d1114141815f1fb4d6ffedca282bf21af34a962a` | `4346861ba8906f99bccfe88476fd589b31f3d697414c6cd03acd8d1faba1c06e` |
| Implementer worker | `d1114141815f1fb4d6ffedca282bf21af34a962a` | `4c34f91a6c68be8234493bb64f25a46a2b5e29e764fe791217ddf768149caeea` |
| Reviewer worker | `d1114141815f1fb4d6ffedca282bf21af34a962a` | `6de8b3ccba401fb8bb8b878394f97280d8da3b3e59d59185de80b61d997c0b4e` |
| Previous Coven | `5c2766e414a9091608933af39d1534710fa39db5` | `69d17b9b14b6fdc85972f5f3c7facabf2cfeacb54b775fbb0d7940b49d154baf` |
| Previous Psyche | `8105c80c0ce8a57cfad936cf03a6a9b6727ac697` | `6e3d9013e42a914e431559faedb8a6c44fd931f4fefd613d4319cd93cdec0d2e` |
| Previous digest worker | `8105c80c0ce8a57cfad936cf03a6a9b6727ac697` | `ef8aaf8f7d841ce367dc45a0c417e14d621787e515c261491087562c20f336a0` |
| Previous verifier worker | `8105c80c0ce8a57cfad936cf03a6a9b6727ac697` | `f72402087dbe1213f027db84068401b91d9f012dcecc663385f5cfc5ea2652f6` |

These are local debug builds, so the digests identify the executables that ran.

| Transcript | SHA-256 |
| --- | --- |
| `approve` | `e5a7ad68cc3bf5ad5207f366d635973f210ff1919cfcc3ddf84c310cec0c6bed` |
| `reject` | `f4ef5f81e0712d60ab97531b521e87da9937520924c791175c8591fb0f3451ef` |
| `refuse` | `a8bdd0c8d0943123fef9a3007fc500c22572ae8c736852b4f6070151ba7a9900` |
| `lost-ack` | `125e42dd58e5a16e70f735c428ff5c26747faf5f3d11405fab9fc8aaca95508f` |
| `readback` | `1517c4940ec7f7d440711e8485cb763d2f63b9a3f9086eb71f19f0e3864e30b8` |

All five cases ran twice and passed both times, with a load average between 60 and 76 from unrelated builds on the machine. After the first run, `readback` gained one check: the merged pair enters no working role while it serves the catalog v1 receipt. The second run, with the runner as delivered, is the one recorded.

```sh
# Use clean checkouts of the exact revisions above and their pinned Rust toolchains.
(cd "$COVEN_CHECKOUT" && COVEN_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --locked -p coven-cli --bin coven)
(cd "$PSYCHE_CHECKOUT" && cargo build --locked -p psyche-cli --bin psyche --bin psyche-implementer-worker --bin psyche-reviewer-worker)
(cd "$PREVIOUS_PSYCHE_CHECKOUT" && cargo build --locked -p psyche-cli --bin psyche --bin psyche-digest-worker --bin psyche-verifier-worker)
# Use absolute paths for the installed executables.
for scenario in approve reject refuse lost-ack; do
  python3 -B profiles/authenticated-automation/qualify_review.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" \
    --implementer "$IMPLEMENTER_WORKER" --reviewer "$REVIEWER_WORKER" || exit 1
done
python3 -B profiles/authenticated-automation/qualify_review.py --case readback \
  --coven "$COVEN" --psyche "$PSYCHE" \
  --implementer "$IMPLEMENTER_WORKER" --reviewer "$REVIEWER_WORKER" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" \
  --digest "$PREVIOUS_DIGEST_WORKER" --verifier "$PREVIOUS_VERIFIER_WORKER"
```

The installed canary used the runtime from #166. Its receipt path requires both retained results, but a direct store caller could close the parent between the reservation check and lane commit. The working-role ledger now serializes the open-parent check and lane commit with parent closure. The regression probes a competing writer during the freshness check and verifies that receipt retention succeeds once the claim returns. [Finding](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7631137383) · [Runtime trace](https://github.com/OpenCoven/psyche/pull/166#issuecomment-7648404697) · [Store fix](https://github.com/OpenCoven/psyche/pull/169)

A second session repeated the canary on the same pair with its own builds, including this runner at its first published commit. [Independent canary](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7649106236)

[#157 closed](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657631193) after the [six installed cases](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657260452) and [ten additional controls](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657264666) passed on `aff3d90908da2b596171436baf4dac5cec10d1a6` with Coven `758aa1195a45a7a9c2e97c896dddfc30dcfd4afd`. The precise kill point between terminal lane commit and read-back remains unobserved.

[Runner instructions](../profiles/authenticated-automation/README.md#qualify-the-working-roles-on-the-installed-pair)

## 2026-12-11 worker timeout and lost effect reply on the delivered pair

Rows 17 and 18 of the [scenario table](../conformance/automation-adoption/SCENARIOS.md) ran against the delivered pair, Coven `a352c8c3025bf25e21b1672e784856521d2bf884` (OpenCoven/coven#1885) and Psyche main `9f82ac9b2395fabb800e90148a5e9e6d90979a45`. Each was rebuilt with `cargo build --locked` from a `git archive` of its exact commit on macOS arm64. The runner is `qualify_timeout.py` from PR #154 at `81bc3504b488f022e76f611ba9ffa7fcda153f3f`. It uses unmodified binaries, disposable state and the original R0 read grant.

| Case | Execution and original attempt | Observed |
| --- | --- | --- |
| Worker deadline after entry (row 17) | `psyche-execution:01M9JQPTPM8WPK00PBK2C2PXBK`, `attempt-run-a1a06c316e354b99980aca948277ea86-1` | The enrolled diagnostic verifier entered and then hung. The runtime ended it at its worker deadline and no worker process survived. The dispatch answered 422 `ILLEGAL_TRANSITION` after 5.018 s. The digest claim, entry and result and the verifier claim and entry were retained at `[1,1]`. |
| Grant and run deadline passed (row 17) | same | After the signed grant and the run deadline (`2026-12-11T14:26:56.560Z`) had passed, lookup stayed `indeterminate` on the original execution. Reconciliation reported `indeterminate` with no result or receipt. Replay answered 422 `ILLEGAL_TRANSITION`. The producer kept its one attempt, `started`, under a `running` run. |
| Restart and complete restore, fresh admission disabled (row 17) | same | Unchanged: `indeterminate`, `[1,1]`, one attempt, no receipt, identical ledger rows. |
| Effect committed, reply lost (row 18) | `psyche-execution:01M9JR0EJVNXVCG7VERMFX1YAM`, `attempt-run-cf9da897a156496aacaaad041e7fe5d0-1` | The verifier's result committed and Psyche was killed before the producer read it. The dispatch answered 422 `ILLEGAL_TRANSITION`. Reconciliation reported `result_available` with no receipt. |
| Retry while unresolved, after restart and after settlement (row 18) | same | `attempt.retry.v1` naming `ambiguous` answered 422 `AMBIGUOUS_RETRY_FORBIDDEN`. Naming `timed_out` or `failed` answered 403 `AUTHORITY_REQUIRED`, because a Psyche run is never retried through the generic route. No worker entered and the producer attempts did not change. |
| Second request (row 18) | same | Answered 409 `OVERLAP_FORBIDDEN` and opened no attempt. |
| Authoritative disposition (row 18) | same | Exact replay returned the original result on the original attempt. It settled once as `receipt-a4007716765b490e9e5eb3578f59df6b`, which verified after complete restore. |

Neither case widened a grant, entered a worker twice or created a second execution or attempt. Containment of a worker that outlives its host stays with the execution host. Row 15 termination evidence was delivered afterwards in Coven [#2049](https://github.com/OpenCoven/coven/pull/2049) and Psyche [#182](https://github.com/OpenCoven/psyche/pull/182), under the narrowed contract Val approved on 11 December, and passed on later merged pairs. Only an authenticated termination row permits a `cancelled` settlement after entry. A timeout, lost answer or missing row stays `CANCEL_PENDING`. [Owner decision](https://github.com/OpenCoven/psyche/issues/99#issuecomment-7629639649) · [Installed stop of each worker](https://github.com/OpenCoven/psyche/issues/188#issuecomment-7688451869) · [Repeat and acceptance](https://github.com/OpenCoven/coven/issues/2015#issuecomment-7768435413)

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `a352c8c3025bf25e21b1672e784856521d2bf884` | `0a2d7571fb467951d2d0847f5d5e321689069a86b167572c6470848a4054922b` |
| Delivered Psyche | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `6369b2fee3386d111af3655270daee9833d5a61567dbaf5ccb4489160fbe9e0a` |
| Digest worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `410965d467865f76ed36184d35b2f2b51f560d103304c5b3a6962247652091ca` |
| Verifier worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `8a8c9d9355b352c456119295cf4cd302e3d1b749f8af9722b87627d583a6ee7a` |
| Diagnostic worker (`psyche-fault-worker` example) | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `a1a9ac0833e9ad4bce836787e64ce97fc1dc488335d41a05e67cd47e8a4d7382` |

These are local debug builds, so the digests identify the executables that ran.

| Transcript | SHA-256 |
| --- | --- |
| `timeout` | `3e0def0dc18ece7baf89e179d9a9beb9e9daf3f15e3fc91bcad81120293d404b` |
| `ambiguous` | `8fa730e056cb0eb9b0af9e1a05b781d6bcca4c10543b8a165a4b234067895182` |

## 2026-12-11 Cave observation kit publication

Slice 3 of [#138](https://github.com/OpenCoven/psyche/issues/138) records the kit Cave pins for `psyche.experimental.cave-observation.v1`. The producer revision is `c2fed26d6fcfd6485e771a2c7ce30228b47de391`, the final head of #142. It stays reachable at `refs/pull/142/head`, and its tree equals the delivered squash `40fc98dac3efbce6b446b1f2fbbf118d36904eaa`. The workflow `.github/workflows/cave-observation-profile.yml` built and smoked both targets at that revision. The kit is experimental, unsigned and not a release. [Workflow run](https://github.com/OpenCoven/psyche/actions/runs/48431731167) · [Publication record](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7629606846) · [Consumer guide at the producer revision](https://github.com/OpenCoven/psyche/blob/c2fed26d6fcfd6485e771a2c7ce30228b47de391/profiles/cave-observation/CONSUMER.md)

| Target | Artifact | Outer ZIP SHA-256 | Inner `tar.gz` SHA-256 | `manifest.json` SHA-256 |
| --- | --- | --- | --- | --- |
| `aarch64-apple-darwin` | `16346483321` | `ccd653b8d6606278a57489250dd7c55d3669bdffb2f6896f096c7fea903a4c52` | `9f3236e5e80644beb472d47805af7c99fea5faa194b81b170c16c63ba505af66` | `3c6a7f3956c01793bb353ea2c50870308a7a9ff9fcc290e1d26e7473a74781e6` |
| `x86_64-unknown-linux-gnu` | `16348140032` | `4b99242daa86fa511dad3669e6b91f0b5edba987f5294ddcb5b4d27973e51d3d` | `3e970837f8102085ec05032a72090b6becde6ad4e099af842a8a752bea527b41` | `c403dede32562c272dc55df8fd47eedfdb25508b0a1b7d1eaa92ce62e9b4ecd6` |

The manifest is `manifest.json` at the root of each inner archive. Both manifests list the same six kinds, and each vector digest equals `crates/psyche-core/tests/fixtures/vectors/SHA256SUMS` at the producer revision.

| Kind | Vector SHA-256 | Schema SHA-256 |
| --- | --- | --- |
| `graph` | `fd10742cb0633589ed8e150a8b865bebcf7115ac96502ca097a5a39e28a54e93` | `aa704c39fb221e132af87923063aebcf9bceeaf0759a0dee4c8568e72692a8f0` |
| `graph_node` | `e54a359eaa131b62da6ef743ae45be5a0bc9e203ce13b607c1cb9ccc209bf1cf` | `0e1c46fa2a28ebeecb18e5cbc007f90b380f04ac7c72ce004478a17ac70fa1c1` |
| `execution_binding` | `1a3496c1483e958f399ba2fc23386396c1b8fa6e38d6a1538307843b2844b705` | `80546d10bed870464ba7b04d89749b33ad3edcebe1d191eab900ecc945af4d6c` |
| `recovery` | `cc34e94d665cb945d2af6404675c06266e6892d5ff60e0cb76c106ea068c810d` | `81f6468eb4d729741a6f9b265f0df7dffc7fe58f23e0992fc2b643454c66bf2d` |
| `approval` | `32913ed310cd15bf99796c2ef780334c555303001ccc328a28780e134006665f` | `0ef5427e74f8456b9c88f5141ae27f3e3ea2b635725c0ba64ec07f67f4542966` |
| `approval_response` | `4ebbcce3da515e44ee6dfe8e2db36e1941fa0df4ac73f66c545f97a85696a3f3` | `ed4ec8a4d1ff4d37cb4120d3daf76f52984fea87026cec6b44d8f5aaa2be53dc` |

The projection member `projection.v1.json` has SHA-256 `fb0136fe2dd207f7f034a85aa2083766dba80e6d0aae4dcf59159cce06fc1c99`.

On each target the hosted job verified the intact kit, refused all seven fail-closed controls and verified the intact kit again. The downloaded macOS archive passed the same smoke on macOS arm64 against its recorded digest. The Linux archive was checked member by member against its manifest and the producer revision, and its runner was executed only by the hosted job.

The archive digest is not reproducible across build hosts. A rebuild from a clean checkout of the producer revision on macOS 27.2.1 arm64 with the pinned toolchain passed smoke and matched 16 of the 18 members byte for byte. The runner binary differed, so the manifest and archive digest differed too. The cause was not investigated. The pinned bytes are the hosted ones.

Both Actions artifacts expire on 9 March 2027. The consumer guide tells Cave to keep the archive bytes with its own fixtures. On 12 December 2026 the owner left retention to Cave, so Psyche creates no release. The pins went to Cave in one comment, and the owner closed #138 the same day. [Owner decision](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7646059838) · [Closure](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7648248725) · [Handoff](https://github.com/OpenCoven/coven-cave/issues/6703#issuecomment-7629619639)

To check a downloaded archive, run the smoke from a checkout of the producer revision on the archive's native host:

```sh
python3 profiles/cave-observation/kit.py smoke --source c2fed26d6fcfd6485e771a2c7ce30228b47de391 \
  --target aarch64-apple-darwin --archive /abs/path/cave-observation-aarch64-apple-darwin.tar.gz \
  --sha256 9f3236e5e80644beb472d47805af7c99fea5faa194b81b170c16c63ba505af66
```

Rollback: Cave deletes its pin. No record, journal or store migrates.

## 2026-12-11 role-catalog canary on the delivered pair

M5 of [#127](https://github.com/OpenCoven/psyche/issues/127) ran against the delivered pair, Coven `a352c8c3025bf25e21b1672e784856521d2bf884` (OpenCoven/coven#1885, which contains the role-catalog pin from OpenCoven/coven#1981) and Psyche main `9f82ac9b2395fabb800e90148a5e9e6d90979a45`. Each was rebuilt from `git archive` of its commit with its pinned Rust toolchain. The binaries ran unmodified on macOS arm64. Every role-catalog case recomputed the admitted set `sha256:2232c611639b3d1f27a993b6a9f053583ce41506aedaf1106645ad71677597fe` and both assignment digests from the signed packet and the catalog v1 pins.

| Case | Execution and original attempt | Observed |
| --- | --- | --- |
| Role-catalog pair | `psyche-execution:01M9JS4CZWRWPFVPC520F4V514`, `attempt-run-a57e3916e07e41488c5c671f341ba904-1` | The host advertised worker admission and catalog v1. Both lanes were admitted with entries `[1, 1]` on one attempt. Exact replay returned identical bytes. Receipt `receipt-1e4e2e638c784d40bba1222d11e06964` verified, and the result and receipt were unchanged after restart with fresh admission disabled. |
| Owner stop before the host permit | `attempt-run-7e11099e50ae4702a229c3dc48ea1441-1`, no execution | The stop committed as `CANCEL_PENDING` and then answered `cancelled`. Admission stayed `withheld` with disposition `permit_withheld`, entries `[0, 0]` and no receipt, also after restart. Dispatch replay was refused with `ILLEGAL_TRANSITION`. |
| Owner stop between the lanes | `psyche-execution:01M9JS5PC894RRN1XETT55Q7CN`, `attempt-run-def7f7adb73940cf987d355ed16c9714-1` | The stop committed with entries `[1, 0]`. The execution stayed `indeterminate` with the stop pending and no receipt through reopen, restart and complete restore. No verifier was admitted. |
| Owner stop racing completion | `psyche-execution:01M9JS6KDE762DYKRKC6QYJSR6`, `attempt-run-17a3f38f146f4b379f939189e943798e-1` | One outcome was kept with entries `[1, 1]`. Receipt `receipt-163e119d037b4d73850bd96fbb52f829` verified after complete restore, and the late stop was refused with `ILLEGAL_TRANSITION`. |
| Verifier terminal write killed before commit | `psyche-execution:01M9JS790FSZ055ZM97QPFR7JV`, `attempt-run-db9fd56d29e3402baab8a383550ebc61-1` | Stayed `indeterminate` on one attempt with entries `[1, 1]` through reopen, restart and complete restore. Replay was refused and no worker entered again. |
| Verifier terminal write held and released | `psyche-execution:01M9JS7P842J56V01CHY51WEQT`, `attempt-run-20e20272eb0a47d7afc22f2a8f3c4c18-1` | Completed on the original execution. Receipt `receipt-e1f5d49936d947489e738514985e6032` verified after restart and complete restore. |
| Lost dispatch acknowledgement | `psyche-execution:01M9JS9ZS3VDNMGRN2F3S4Y7YZ`, `attempt-run-dbda7fc8f5a44b978d31af597ebf1d25-1` | After restart with fresh admission disabled, reconcile reported `result_available` on the original execution and attempt. The recomputed role assignments matched and the result settled once. Receipt `receipt-8b3c5e401ef64df2b025280846074b75` verified after a second restart and a complete restore, with byte-identical worker ledger rows. |
| Previous pair's receipts on the delivered pair | previous receipts `receipt-0b5b8b78b05b4f9d8a4326df28898a70` (single digest) and `receipt-2a9c851e9ab343dcbc48a2f3b25bb4fb` (original pair) | The previous pair settled both receipts on 2 attempts and the stopped home was copied. On a copy, the delivered Psyche verified both offline with fresh admission disabled, byte-identical to the previous Psyche's output. The delivered pair served both receipts with attempts still 2 and pair entries `[1, 1]`, also after restart. The backup's 10 SQLite files were unchanged, and the previous pair served both receipts from a fresh copy of it. |

The owner accepted the lost acknowledgement as the recovery case for a committed result. A kill between the verifier's terminal commit and Psyche's read-back is not qualified for this profile: the interruption runner's `after` case holds that point with the data-directory lock, which Psyche takes only for a packet that can carry a protected step. [Owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7622103427)

A previous Coven does not start on a store that a newer Coven has opened. Roll back from the matched backup. The earlier scratch-runner runs of these cases, including the hold-window misses under load, are recorded on the issue. [M5 record](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7623390049)

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `a352c8c3025bf25e21b1672e784856521d2bf884` | `12984d2b573e52ec97663c088067a453112455f3b4057c5f6f60be78b6fef783` |
| Delivered Psyche | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `16fc5fdfe3fa7bbaf3230048327f2f001e70e36a7192ff341b00a0999845b6a9` |
| Digest worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `2b09cca5943e93e15cd6e1da6613baf1c7adf6299d138758aa977d9e2eb9f874` |
| Verifier worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `3de74c564e96b102859c28fe85efec83cda1d6e20bfdd953df4b8e56c7acb057` |
| Previous Coven | `1deb1286c551868ec17d27bb4d912406b597eff4` | `11fc86c756d3d117ac560dbb8f1925dcced2c688585e62b7e68d8f0bf6ab796a` |
| Previous Psyche | `c58d2f70acffc3a4848c177a1620f19c1066d4de` | `fec22a6a61c06078c620a491029bd518f2327f7bd4e4fe389e338c1dac101990` |
| Previous digest worker | `c58d2f70acffc3a4848c177a1620f19c1066d4de` | `8beaf22d76f43168697065dba58ff724a36a16643bed7abc13d02885e1eaa745` |
| Previous verifier worker | `c58d2f70acffc3a4848c177a1620f19c1066d4de` | `9c537a71ac646aa9b64e391996ba4173155c2793dc8ca4d87f29d35d66092982` |

These are local debug builds, so the digests identify the executables that ran.

| Transcript | SHA-256 |
| --- | --- |
| role-catalog pair | `2582b608e771ebc1c4bcb54808762aa28ed4aabd687b0a5ca008d22c0734df26` |
| stop, `before` | `a904b79c59f188fe151a6554012c7d27775020bdda82a44792a056d3cd7517cb` |
| stop, `between` | `7bcf63e48cd4b98402465b8738cca469175e2e6d3bd5265d29bdd37eb154a85d` |
| stop, `race` | `474c1c5f0cb0586b632ab0c585cb8b50d039a434b96520139068ad6e4478b9af` |
| terminal write, `before` | `6148d1f1cc68c8e6074b6b970888da58484ec40880d2b8e0e69536cf5f584a01` |
| terminal write, `control` | `c42f0a0aeab3c12b57514d09f9f90eec196ff6606ba74b0e8ee4731c0d152c7b` |
| lost acknowledgement | `7f9b24516868f578bb2698cba48bcdb29f266b0b1605f981bcbfc602f6eb2899` |
| previous pair's receipts | `16ce79f349208d38a0d756ce93e0bd551082ddc279438d7e5cefa4cc595a1aeb` |

The first lost-acknowledgement attempt ended before any case logic because the producer daemon did not start under a load average near 60. The second attempt is the one recorded.

```sh
# Use clean checkouts of the exact revisions above and their pinned Rust toolchains.
(cd "$COVEN_CHECKOUT" && COVEN_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --locked -p coven-cli --bin coven)
(cd "$PSYCHE_CHECKOUT" && cargo build --locked -p psyche-cli --bin psyche --bin psyche-digest-worker --bin psyche-verifier-worker)
# Use absolute paths for the installed executables.
for scenario in pair before between race; do
  python3 -B profiles/authenticated-automation/qualify_role.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
for scenario in before control lost-ack; do
  python3 -B profiles/authenticated-automation/qualify_role_interrupt.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
python3 -B profiles/authenticated-automation/qualify_m5_upgrade.py \
  --coven "$COVEN" --psyche "$PSYCHE" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE" \
  --digest "$PREVIOUS_DIGEST_WORKER" --verifier "$PREVIOUS_VERIFIER_WORKER"
```

[Runner instructions](../profiles/authenticated-automation/README.md#qualify-the-role-catalog-pair-on-the-installed-pair)

## 2026-12-11 worker admission on the delivered pair

Per-assignment worker admission ran against the delivered pair, Coven `a352c8c3025bf25e21b1672e784856521d2bf884` (OpenCoven/coven#1885) and Psyche main `9f82ac9b2395fabb800e90148a5e9e6d90979a45`, which contains #153, rebuilt from `git archive` of each commit with their pinned Rust toolchains on macOS 27.2.1 arm64. The runners are `qualify_stop.py`, `qualify_interrupt.py`, `qualify_pair.py`, `qualify_outcome.py` and `qualify_installed.py` at that Psyche commit. They use unmodified binaries and disposable state, and they grant nothing. The previous pair is Coven `671a99a61e63d10343e804970bc9c21597e37d09` and Psyche `c58d2f70acffc3a4848c177a1620f19c1066d4de`. All 14 cases passed on their first run on 11 December 2026.

Psyche has asked the producer to admit each worker assignment since #153. Until Coven #1885 landed, Coven main did not answer that request, so a fresh pair execution on the delivered pair ended `indeterminate` with both entry counts at zero. The delivered Coven advertises `coven.psyche.worker-admission.v1` on both pair profiles. It decides each assignment under the writer gate that also serializes the owner's stop.

| Case | Execution and original attempt | Observed |
| --- | --- | --- |
| Stop before the host challenge | no execution, `attempt-run-bf38e7e784c44f1589aca6add803d693-1` | The stop committed as `CANCEL_PENDING` with counts `[0, 0]` and the producer withheld the host permit. The same stop then answered `cancelled`, and reconciliation reported `confirmed_no_entry`. After restart with fresh admission disabled the answers were the same, with no mapping and no receipt. Dispatch replay got `ILLEGAL_TRANSITION`. One attempt. |
| Stop between the workers | `psyche-execution:01M9JPYMGAA2406JG58AA01EH3`, `attempt-run-006140800f4e4f1d9edecba4143ee743-1` | The stop committed at `[1, 0]` while the digest worker was running. The producer withheld the verifier's admission. The digest claim, entry and result were retained and no verifier claim exists. The execution stayed `indeterminate` and the stop stayed `CANCEL_PENDING` through reopen, restart with fresh admission disabled and complete restore. Dispatch replay got `ILLEGAL_TRANSITION`. No receipt. |
| Stop between the workers, failing pair | `psyche-execution:01M9JPYTXB0FQ9E9PWAEMY65XS`, `attempt-run-3652344197bf41caa0aa88b17e2fcbdc-1` | The same on `coven.psyche.two-lane-digest.v2`: counts `[1, 0]`, `indeterminate`, `CANCEL_PENDING`, no receipt. |
| Stop racing the terminal write | `psyche-execution:01M9JPYZQFP2JZBXAZJKAEFBFC`, `attempt-run-14509932ff29458e89cad16589f0d42c-1` | The stop committed at `[1, 1]` as `CANCEL_PENDING` while the verifier's terminal write was held. After release exactly one outcome was retained and the producer settled it on the original attempt. Receipt `receipt-6392c074a4bd4474ae0a724779395ef2` verified after restart with fresh admission disabled and after complete restore. A later stop got `ILLEGAL_TRANSITION`. |
| Stop racing the terminal write, failing pair | `psyche-execution:01M9JPZ52QCQW6GCNT8FRWT5YY`, `attempt-run-813bbe8ab84a4fdda8a5d4158c17602c-1` | The digest lane succeeded and the verifier lane failed. The aggregate names the verifier as the failed dependency. Receipt `receipt-083841a7a924423488ca4c37cdd1398c` verified after complete restore. A later stop got `ILLEGAL_TRANSITION`. |
| Killed before the terminal commit | `psyche-execution:01M9JPZBT3XB4VT1R2WRJTTK5X`, `attempt-run-d166ea35768f44aba41333f5affc6700-1` | Stayed `indeterminate` at `[1, 1]` through reopen, restart with fresh admission disabled and complete restore, on one attempt. No receipt and no second entry. |
| Killed after the terminal commit | `psyche-execution:01M9JPZHW73RJPJ981SF791V4P`, `attempt-run-4b1bfa829c904f899d818106670e31f1-1` | A fresh process recovered the result and the aggregate with fresh admission disabled. Receipt `receipt-f367ed5e043241298c2aee95ad959511` verified after complete restore. |
| Terminal write held and released | `psyche-execution:01M9JPZQTS8ATJTW3X22TTZQPW`, `attempt-run-eec72788fe1d4e5e8cc27eaf558c041b-1` | Completed on one attempt at `[1, 1]`. Receipt `receipt-38e6152671b6431d848330d5adf9304a`. |
| Pair | `psyche-execution:01M9JPZXRT0X392GPASGW6S0E8`, `attempt-run-c588b72a405e4729995b67e57c695668-1` | The producer refused three invalid or unsupported requests before any attempt and one changed replay with `ADOPTION_REPLAY_MISMATCH`. The host records show `analysis.read` with one read scope for the digest worker and no grant for the verifier. Receipt `receipt-205a0b0cd6a74b91afc0e3ce2a09a7c5` verified at `[1, 1]` after restart and restore with fresh admission disabled. |
| Pair, lost dispatch acknowledgement | `psyche-execution:01M9JQ03AP1D8QTRHJNC3TW8SQ`, `attempt-run-075782b8f29b40dca135f8e1178a7899-1` | After restart with fresh admission disabled, reconcile recovered the result before settlement. Receipt `receipt-c10f38ac47c144d4959e1ec10cec3803`. |
| Terminal worker failure | `psyche-execution:01M9JQ0DE6GWW9NKFQ8CTVQ0XW`, `attempt-run-f481f9437c3b48c48c27f57029dd1c79-1` | Failed receipt `receipt-dbb3bac70b124f13a12b7d45dd0e7c09` names `expectation_mismatch` on the verifier step, and the producer attempt is `failed` with a null failure class. The producer refused 8 changed requests with `ADOPTION_REPLAY_MISMATCH`. The consumer refused a changed request, enrollment and attempt. The receipt verified after restart and complete restore. An incomplete restore returned `indeterminate` without the worker ledger and `not_found` without the execution store. |
| Terminal worker failure, lost dispatch acknowledgement | `psyche-execution:01M9JQ0TFBAJSZ6MKQ66KBK1PC`, `attempt-run-005e2958b82d450f98c3ed76421bd5b7-1` | Reconcile recovered the failed aggregate before settlement with fresh admission disabled. Receipt `receipt-ee1c55843ab2476f9f4b27a6083fc6d8`. |
| Single-digest profile | `psyche-execution:01M9JQ171FS0X50PGMCZHM105E`, `attempt-run-6b9dd28987534dc5833405decc4878a7-1` | The lost-acknowledgement control recovered before settlement with worker dispatch counts 0, 1 and 1. Receipt `receipt-e2e446265b304cc9b0a3fa2708ea6fca`. The changed-correlation control was refused with `ADOPTION_REPLAY_MISMATCH`. The interrupted-recovery control stayed `indeterminate`. |
| Rollback to the previous pair | receipts `receipt-8152e0628b7d42f2ab7fd6d8a3344742` (single digest) and `receipt-a00605a18e894abe8ac65a1b2a31abc7` (pair) | The delivered pair settled both through worker admission. The previous pair, which advertises no worker admission, reopened and verified both on a copy of that home with unchanged entry counts, 1 and `[1, 1]`, and 2 attempts. The delivered pair read them again afterwards. |

A stop that commits before a worker's admission keeps that worker out. A stop that commits after a worker entered does not undo it: the execution stays `indeterminate` and the stop stays `CANCEL_PENDING` until the original result is retained. Nothing entered a worker twice or created a second execution or attempt.

Three things are not covered here. On this pair nothing terminates a worker that already entered. That was delivered afterwards in Coven [#2049](https://github.com/OpenCoven/coven/pull/2049) and Psyche [#182](https://github.com/OpenCoven/psyche/pull/182). A worker that outlives its host is tracked with [Coven #804](https://github.com/OpenCoven/coven/issues/804). An earlier producer refuses a producer store that holds an owner stop, as the producer's contract states, so rollback covers stores without one. Worker timeout and a lost effect reply were qualified afterwards in [#154](https://github.com/OpenCoven/psyche/pull/154). [Record](#2026-12-11-worker-timeout-and-lost-effect-reply-on-the-delivered-pair)

Four role-catalog cases ran on the same binaries with a local runner that is not in this repository, so they are an observation and not retained evidence. The `coven.psyche.role-catalog.v1` profile advertised the same worker admission. A role-catalog pair settled at `[1, 1]` and verified after restart. Stop before the host challenge ended `confirmed_no_entry` at `[0, 0]`. Stop between the workers stayed `indeterminate` at `[1, 0]`. Stop racing the terminal write kept one outcome and verified after complete restore. [#127](https://github.com/OpenCoven/psyche/issues/127) owns the role-catalog record.

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `a352c8c3025bf25e21b1672e784856521d2bf884` | `5a54f4f5c90f585d8ce483029b18b6a824e8e2bae8898b500f8f633c73211dd2` |
| Delivered Psyche | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `ebfc53e86cc51ccfb110260c7d2ef1e9e1819fcae9fb2b4070d5ecfef25f7807` |
| Digest worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `8ca84b25e81bca3a9d29708a9f5c972352109134a6b883f0462d9e985d75a217` |
| Verifier worker | `9f82ac9b2395fabb800e90148a5e9e6d90979a45` | `3a960e7f240c3fbb3f04571cc09dd3cd2d7ade372ecbc292e83f2bb917bfa0c5` |
| Previous Coven | `671a99a61e63d10343e804970bc9c21597e37d09` | `b1c9763098e170a7edfb5ec64eaf9ffeb31ab98e3916b101e8e7068324acf48c` |
| Previous Psyche | `c58d2f70acffc3a4848c177a1620f19c1066d4de` | `40b5c3d02924dafbb11aa1a2cb334490dc12e411291eabe32926d5a1d291a474` |

These are local debug builds, so the digests identify the executables that ran.

| Transcript | SHA-256 |
| --- | --- |
| stop, `before` | `c163bfe5883a72f132f2d171f98e67a2860a935b311cd68d7e7b7ff2fa5b2d8b` |
| stop, `between` | `9e8fe2b5f00c83438297cb3dfdeae0d14376e67b226d36f87508e6310bfdf829` |
| stop, `between`, failing pair | `f43127cafa789b396842bf4f79b0c8f17176a78c62319a8ed72a575348ff542f` |
| stop, `race` | `3a67059cb7be5a022f84d59e4238b4e9e0a4c87b19a835f53abedb71370833e5` |
| stop, `race`, failing pair | `44d15b49c291e768110ffee03ca4a9787273fced7b2ca63146780c4234a508ca` |
| interruption, `before` | `c556f0ad78a910ae237c71baecf60820c108bf8cff528ba0b7aad8687d3697bf` |
| interruption, `after` | `91b06d12b64b159482423193eba06e8e05259d20746944615b02bc3fed93dd7a` |
| interruption, `control` | `3aa2ec20364e4bd7fd883b7309f80634ed60d7403099896ecdb4be151aae6047` |
| pair | `052af3439bab0613aabebcdad633655553435ac7edd3323e5c13ad364aaa561f` |
| pair, lost acknowledgement | `c919edf7fd411207e756612733b7f4d30d753ed634c050e5b498b7e2356a746d` |
| terminal failure | `8a1f01b86632035520788c318ba085fa29252347cd320518af0d0adb25afc35b` |
| terminal failure, lost acknowledgement | `6d8ca6e12e9e5f20e2fec400cf269711b6f2f65b2e4f44ac0473a358cc956ad9` |
| single-digest profile | `e12e960ef4b1afbee69a9325bdbd0f069e53094760197af8a281d0ca9d916574` |
| rollback | `4bfc70673c89464ed178f07fe5ceb70c9aa26343e73d68455e8e2ff851c42114` |

## 2026-12-10 terminal worker failure on the delivered pair

Scenario 5 ran against the delivered pair, Coven `7c49d9e947ea84bbe359628b04fc30929d3e9fc2` (OpenCoven/coven#1923) and Psyche main `40fc98dac3efbce6b446b1f2fbbf118d36904eaa`, which contains #129, rebuilt from `git archive` of each commit with their pinned Rust toolchains on macOS arm64. The runners are `qualify_outcome.py` and `qualify_interrupt.py` from PR #131 at `277666eded81bc5ac71af341ae2d4e9f918a22fa` (GitHub-signed). They use unmodified binaries and disposable state. The previous pair is Coven `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` and Psyche `c59fede55b8de0967f6e2214af1b13d0f7a45ef5`.

| Case | Execution and original attempt | Observed |
| --- | --- | --- |
| Authenticated failure with a retained success | `psyche-execution:01M9ER066FKZ10EZFH4606J0T2`, `attempt-run-48c18ade06a14475ad07310a070c7c47-1` | The digest lane succeeded and the verifier lane failed with `expectation_mismatch`. The aggregate names the verifier as the failed dependency. One new entry per worker on one attempt. Failed receipt `receipt-bd06ae14dadf4bf9a4786b144a78a56c` carries exactly `{"disposition":"failed","partialFailures":[{"step":"verifier","reason":"expectation_mismatch","recovered":false}],"recoveryDisposition":"not_required"}`. The producer attempt is `failed` with a null failure class. |
| Exact replay | same | Dispatch, lookup and settle returned identical bytes and entered nothing. |
| Changed correlation | same | The producer refused 8 changed requests with `ADOPTION_REPLAY_MISMATCH`. The consumer refused a changed request, enrollment and attempt. |
| Restart and complete restore, fresh admission disabled | same | The same aggregate and receipt verified. Ledger-wide worker entries stayed `[2, 2]`, which includes the earlier original-pair run. |
| Incomplete restore | same | Without the worker ledger, `verify`, `lookup` and `adopt` returned `indeterminate`. Without the execution store they returned `not_found`, `not_found` and `admissions_disabled`. Neither returned a result or entered a worker. |
| Previous pair | same | The previous Psyche refused the outcome packet and receipt as `invalid_packet` and still verified both earlier receipts. The previous Coven answered the outcome key with `CAPABILITY_UNSUPPORTED`, and with `ADOPTION_REPLAY_MISMATCH` under the original pair profile. From the matched pre-opt-in backup it reopened `receipt-fe72ae8b0d6941849978cde5f157e05c` and `receipt-4d9ab5bc267240838db47cdf24d9bbb4`. |
| Lost dispatch acknowledgement | `attempt-run-1f798f993a284980b541b2368a473a06-1` | After restart with fresh admission disabled, reconcile recovered the failed aggregate before settlement. Receipt `receipt-7b5b77358f6742518d9e7d6997e09417`. |
| Matching expectation | `psyche-execution:01M9ER1MDB1QPHHKSABZ40WQKE`, `attempt-run-0705d3aeccbc4955961d7eaba3cd9410-1` | Both lanes succeeded. Receipt `receipt-631ad2272eda4507a1c241b3040e8297`. |
| Failure write killed before commit | `psyche-execution:01M9ER28ATDRE686R3BPKK78XA`, `attempt-run-b1afe4800ba744d385caff295313d563-1` | Stayed `indeterminate` through restart and complete restore on one attempt. No receipt and no second entry. |
| Failure write killed after commit | `psyche-execution:01M9ER2SHDVQ5SX30XZ9NQZS9T`, `attempt-run-2128053e2c3947aab575d4b85b80543f-1` | A fresh process recovered the failed aggregate. Receipt `receipt-227bf369012c4b2db7bdaa9db90ea372` verified after restart and complete restore. |
| Failure write held and released | `psyche-execution:01M9ER3H5JN2HA2SZQXFQD23FH`, `attempt-run-2461c9fec0204209b8f5b797eee1ffaa-1` | Completed as failed. Receipt `receipt-413a2b1843fb4880ab69b367b4137d1f`. |

Only the authenticated, correlated failure record settled as a failure. A missing ledger, a lost acknowledgement before recovery and an uncommitted terminal write all stayed `indeterminate`. Nothing entered a worker twice or created a second execution or attempt. The original pair profile behaved as before on the same binaries, in all three interruption cases.

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `7c49d9e947ea84bbe359628b04fc30929d3e9fc2` | `cfe688611cb1bbfb3ba34d328a1b389daa5450940ebe302ec1e9fec9efbffc6c` |
| Delivered Psyche | `40fc98dac3efbce6b446b1f2fbbf118d36904eaa` | `aa91186b9c0e9c3869fdd75c1fb7dba4c928495708d222c9ba0943ac46277251` |
| Digest worker | `40fc98dac3efbce6b446b1f2fbbf118d36904eaa` | `9ec24e81c60e00b6afb6c367b799a22121dcfd54ac8496c7b74e2775819ba929` |
| Verifier worker | `40fc98dac3efbce6b446b1f2fbbf118d36904eaa` | `d7b0d59dc97bcde03e56f726bc5ba89c3fc2bea6d5fc3959eaa25f253bd9835d` |
| Previous Coven | `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` | `bc5965c333cc13d76dd5738cf280c27cf5abfcb80debc2d193e2ffa410a8f0da` |
| Previous Psyche | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `cbc77753e6fa527785d66555a0bd6c4d3c38ddc4185575eac62d530c173376ce` |

These are local debug builds, so the digests identify the executables that ran.

| Transcript | SHA-256 |
| --- | --- |
| failure with previous pair | `71cbe530eb73e1de9f2008c422c9bd974efa365502c08bb81a5b1cebc4fa1249` |
| lost acknowledgement | `22c3570129884af780da3b34fcf8dd23120826c33c1812489a91e43557b46d97` |
| matching expectation | `a8b6d23bf5788accb0bf9bd132390b0f6a701bce254931abca7cbfbc2b2e434b` |
| failure write, `before` | `d432aab71e6bf58ff91ee99664736f418056114bc555ebddb943a6645be2e0c2` |
| failure write, `after` | `7aa37f7568cfd1aee37d0df226285e494571a7e2a08847fcd183788018a76288` |
| failure write, `control` | `039fcaa4664036335ac05eff189715a08e1d546d2425257568bb101fa4c9d93f` |
| original pair, `before` | `c5440d77e42e17f1687714b2fd5a1a3a0b689e8578cbc84e46b05f89bd201b23` |
| original pair, `after` | `6af7cfd3414e5d3f6fe475903c95bae2cb20cf88a0491329081ba1854e5860ea` |
| original pair, `control` | `4b285575be3492a3bb7d77eb86498ab070c26a12e79687a264993f8dd16341ce` |

```sh
# Use clean checkouts of the exact revisions above and their pinned Rust toolchains.
(cd "$COVEN_CHECKOUT" && COVEN_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --locked -p coven-cli --bin coven)
(cd "$PSYCHE_CHECKOUT" && cargo build --locked -p psyche-cli --bin psyche --bin psyche-digest-worker --bin psyche-verifier-worker)
# Use absolute paths for the installed executables.
python3 -B profiles/authenticated-automation/qualify_outcome.py \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
  --previous-coven "$PREVIOUS_COVEN" --previous-psyche "$PREVIOUS_PSYCHE"
python3 -B profiles/authenticated-automation/qualify_outcome.py --lose-dispatch-ack \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER"
python3 -B profiles/authenticated-automation/qualify_outcome.py --expectation match \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER"
for scenario in before after control; do
  python3 -B profiles/authenticated-automation/qualify_interrupt.py --case "$scenario" --expectation mismatch \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
  python3 -B profiles/authenticated-automation/qualify_interrupt.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

[Acceptance tracker](https://github.com/OpenCoven/psyche/issues/98) · [Verification record](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7571410484) · [Contract](https://github.com/OpenCoven/psyche/issues/120)

## 2026-12-06 active-lane interruption on the delivered pair

Scenario 12 ran against the delivered pair, Coven `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` and Psyche `c59fede55b8de0967f6e2214af1b13d0f7a45ef5`, rebuilt with their pinned Rust toolchains on macOS arm64. The runner is `qualify_interrupt.py` at signed commit `8fa6dae9bca5fb6a3b232f6f6f9db40f1b94884e`. It uses unmodified binaries and disposable state. It holds the verifier lane with a SQLite write lock on the worker ledger and an exclusive lock on the data directory, both taken from the runner's own process.

| Case | Interruption | Execution and original attempt | Observed |
| --- | --- | --- | --- |
| `before` | Entry committed, worker exited, Psyche killed while waiting to commit the terminal result | `psyche-execution:01M963KM0VM05NA4HXGWG2BW80`, `attempt-run-e42a90692f594780b5927f5369ae0367-1` | Both claims, both entries and the digest result reopened byte for byte. The lane stayed `indeterminate` after reopen, after restart with fresh admission disabled and after complete restore. Dispatch replay returned `ILLEGAL_TRANSITION`. Entries stayed `[1, 1]` on one attempt. |
| `after` | Terminal result committed, Psyche killed before readback | `psyche-execution:01M963M332RVCPQ4KB83PGT115`, `attempt-run-4fa660100bc746549627893e7bec2a2e-1` | A fresh process recovered both results and the aggregate. Receipt `receipt-8f0dc0eb4e14458c92f1d1906d829ed5` verified after restart and complete restore. Entries stayed `[1, 1]` on one attempt. |
| `control` | Same commit held, then released without a kill | `psyche-execution:01M963MFM3V6W7S2BSEJEEJNQZ`, `attempt-run-147ec213728a44978a144ffea5f6dea8-1` | The dispatch completed. Receipt `receipt-5539787d31434f38b00ba6467985c357` verified after restart and complete restore. |

A terminal write that never committed is not recovered as a result. It stays `indeterminate` and blocks redispatch, which is the required outcome for an unconfirmed effect. Nothing in these runs entered a worker twice or created a second execution or attempt.

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` | `bc5965c333cc13d76dd5738cf280c27cf5abfcb80debc2d193e2ffa410a8f0da` |
| Delivered Psyche | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `cbc77753e6fa527785d66555a0bd6c4d3c38ddc4185575eac62d530c173376ce` |
| Digest worker | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `96a9bbf7a07f13f785a57d36e32521a0e1535039384eaade5bfd86b9875045c8` |
| Verifier worker | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `1e944c8a21951a1fa9d70c5a7a82a9ec504ef14411ad49e6ea5086536e7bd5fb` |

These are local debug builds, so the digests identify the executables that ran and differ from the earlier delivery record's builds of the same sources.

| Transcript | SHA-256 |
| --- | --- |
| `before` | `658774d03a737d49eba968cf836d7a867a14fa223708849313c04d753b868428` |
| `after` | `48d9eb620938de7f4b482989022c5a442105a7bfc1e7477b3d92a8b3ce3f514d` |
| `control` | `ec69f41292aabbe981a8ec429551f97ac2bc0cb1d45c701fcdd0732dcd3076f6` |

```sh
# Use clean checkouts of the exact revisions above and their pinned Rust toolchains.
(cd "$COVEN_CHECKOUT" && COVEN_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --locked -p coven-cli --bin coven)
(cd "$PSYCHE_CHECKOUT" && cargo build --locked -p psyche-cli --bin psyche --bin psyche-digest-worker --bin psyche-verifier-worker)
# Use absolute paths for the four installed executables.
for scenario in before after control; do
  python3 -B profiles/authenticated-automation/qualify_interrupt.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" || exit 1
done
```

Authenticated terminal worker failure was delivered afterwards in Psyche [#129](https://github.com/OpenCoven/psyche/pull/129) and Coven [#1923](https://github.com/OpenCoven/coven/pull/1923) and passed on the delivered pair. [Record](#2026-12-10-terminal-worker-failure-on-the-delivered-pair) Containment of a worker that survives its host stays with [#99](https://github.com/OpenCoven/psyche/issues/99).

[Acceptance tracker and verification records](https://github.com/OpenCoven/psyche/issues/98)

## 2026-12-06 protected two-worker delivery

Psyche #118 landed at `6fd0f85764d7a18b3abcb66f1408f1d8978daa84`. Psyche #124 followed at `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` and its main checks passed before Coven #1893 entered the protected queue. Coven #1893 landed at `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` with parent `e38f0540ff39e80d1b80db70dda74c2766e3f646`. Its feature patch matches signed producer source `103d5a26710616697d60bf0b5d5bff90b267c3f3` byte for byte. [Psyche #118 main CI](https://github.com/OpenCoven/psyche/actions/runs/47525655867) · [Psyche #124 main CI](https://github.com/OpenCoven/psyche/actions/runs/47624551079) · [Psyche #124 Delivery readiness](https://github.com/OpenCoven/psyche/actions/runs/47626167373) · [Coven merge group](https://github.com/OpenCoven/coven/actions/runs/47626399007) · [Coven main CI](https://github.com/OpenCoven/coven/actions/runs/47628604601)

Rebuilt both delivered revisions with their pinned Rust toolchains and ran the opt-in profile against disposable macOS arm64 state. The original authenticated Threads proposal reopened after restart with zero executable bindings, worker entries or writes. Both approval runs held at zero consumptions and writes before consent, then recorded one of each after matching consent. The lost acknowledgement preserved the original attempt and both worker results through restart. Changed scope and stale consent were refused. Complete cold restore verified the signed receipt. Missing and pending-only protected state returned `storage_unavailable`.

The approval lost-acknowledgement case retained attempt `attempt-run-21ca75988a914b26ba37a83d12ea11ab-1` and receipt `receipt-58968c2206ab4b0c928d2339db2ef369`. Signed expiry reopened receipt `receipt-289c7181d6734491bb36a1f306be1f65` and owner withdrawal reopened `receipt-f8ee49b3833b45f5841b430116238d70` on their original attempts after restart and matched restore with fresh admission disabled. Each kept both worker results, one entry per worker, zero approval consumptions and zero protected writes. A reservation reply arriving after the signed deadline returned `AUTHORITY_REQUIRED`. Its existing signed approval kept the parent unresolved with both results retained and zero consumptions or writes. Rewinding either ledger alongside the producer database could not issue a new closure.

The matched pre-opt-in predecessor replay verified digest receipt `receipt-521bd08ec839428b98643133625c8676` with one host entry and fresh admission disabled. The prior v1-capable readers independently recovered their matched pre-opt-in backup with fresh admission disabled. Both restore paths preserved the newer database evidence.

| Executable | Source SHA | SHA-256 |
| --- | --- | --- |
| Delivered Coven | `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` | `973c8b782ac1042e100592f6f5fc8a575e92e3dd4cde280a215637035798bdbd` |
| Delivered Psyche | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `543dbed8079f831f4c04450ff3fb4cdb4623404f612140f1053a1ab3fdb950a4` |
| Digest worker | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `7f96c0d2f87c85f64e6c8a0259b48a38e7c6792abac1b29ca65bea3c2867ed20` |
| Verifier worker | `c59fede55b8de0967f6e2214af1b13d0f7a45ef5` | `f7fef1358a3724cbec4da8cf5392e0dc78f7b5259ea93c027bf630630a0ed2e4` |
| Digest predecessor Coven | `e38f0540ff39e80d1b80db70dda74c2766e3f646` | `1fbddc11938e6403975c8956f47f9f7a82cdf482200ba8c813be70681471f8ba` |
| Digest predecessor Psyche | `943b6f4392c64d501a6f7e340439613e4414b025` | `792c6ba812880a907189622b30b3966f9cf33f8df98f4aeb3bd7edf3c3c82c7d` |
| v1-capable predecessor Coven | `864fb3504b2ad84345d1cc36bf00f083a3f1a6eb` | `b2bf8ae5c53bfd16d98bfad90b1bb521c4522fb7dafbbc258549690cfada2c67` |
| v1-capable predecessor Psyche | `6fd0f85764d7a18b3abcb66f1408f1d8978daa84` | `69083147f9ff1c71c77d8d858746dadf2550c5acb9bbed64d6f3c4a07abc4a77` |

```sh
# Use clean checkouts of the exact revisions above and their pinned Rust toolchains.
(cd "$COVEN_CHECKOUT" && COVEN_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --locked -p coven-cli --bin coven)
cd "$PSYCHE_CHECKOUT"
cargo build --locked -p psyche-cli --bin psyche --bin psyche-digest-worker --bin psyche-verifier-worker
# Use absolute paths for the installed executables, including the matched predecessors.
python3 -B profiles/authenticated-automation/qualify_protected.py \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
  --previous-coven "$DIGEST_PREVIOUS_COVEN" --previous-psyche "$DIGEST_PREVIOUS_PSYCHE"
python3 -B profiles/authenticated-automation/qualify_protected.py \
  --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
  --previous-coven "$DIGEST_PREVIOUS_COVEN" --previous-psyche "$DIGEST_PREVIOUS_PSYCHE" --expiry-only
for scenario in expiry expiry-race withdrawal approval race issued rollback; do
  python3 -B profiles/authenticated-automation/qualify_protected_close.py --case "$scenario" \
    --coven "$COVEN" --psyche "$PSYCHE" --digest "$DIGEST_WORKER" --verifier "$VERIFIER_WORKER" \
    --previous-coven "$V1_COVEN" --previous-psyche "$V1_PSYCHE" || exit 1
done
```

The protected profile is qualified on disposable state. #98 remains open for authenticated terminal worker failure and the remaining active-lane interruption and recovery evidence. [Terminal worker failure #120](https://github.com/OpenCoven/psyche/issues/120) · [Active-lane recovery #99](https://github.com/OpenCoven/psyche/issues/99)

[Acceptance tracker and verification records](https://github.com/OpenCoven/psyche/issues/98)

## 2026-12-03 experimental publication and store admission

PR #86 delivered the experimental task and lane projections at `323662e818fa13adf4cfe0ce04512bad572b9320`. The squash matches Cody’s reviewed tree. Main CI, all three G2 relationships, contributor qualification and Delivery readiness passed. Issue #11 closed with evidence for rows 4–7 and 15. The packages remain experimental. [Verified squash](https://github.com/OpenCoven/psyche/pull/86#issuecomment-7378956869) · [Publication receipt](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7378964648)

PR #94 landed the single-worker automation canary in signed squash `92396d457d571fb64f23f4f5bb46cd8e2ef3bf98`. Its installation and the unresolved two-worker contract are recorded separately in #98. [Single-worker delivery](https://github.com/OpenCoven/psyche/pull/94) · [Two-worker verification](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7379107159)

PR #103 landed its site search fix in signed squash `ac0864cd33b1946af623f1aa53107ea3431f90d0`. The deployed site passed 482 checks and both eight-case controls. The site owner closed #102. [Public browser acceptance](https://github.com/OpenCoven/psyche/issues/102#issuecomment-7383377325) · [482 checks and both eight-case controls](https://github.com/OpenCoven/psyche/pull/103#issuecomment-7383454402) [Site delivery](https://github.com/OpenCoven/psyche/pull/103)

Approval consumption reached main in signed squash `b711049497d7bbd30d8965020618d7beec2ad475` through #104. The signed squash passed both public store entry points and a populated backup restore on macOS. [Native replay on the squash](https://github.com/OpenCoven/psyche/pull/104#issuecomment-7385460797) · [Cody’s final review](https://github.com/OpenCoven/psyche/pull/104#pullrequestreview-6173801175) · [Verified main push](https://github.com/OpenCoven/psyche/pull/104#issuecomment-7386120870)

Lease admission and revocation reached main in signed squash `9c1fe150628b726bf3509fb0fa07cf25246b305e` through #105. On Rust 1.89.0 both generic store entry points refused direct lease writes, the typed methods admitted a lease and revocation, and the pre-write backup restored on the actual predecessor. [Native replay on the squash](https://github.com/OpenCoven/psyche/pull/105#issuecomment-7387573342) · [Cody’s final review](https://github.com/OpenCoven/psyche/pull/105#pullrequestreview-6175279997) · [Verified main push](https://github.com/OpenCoven/psyche/pull/105#issuecomment-7388410487)

Task and lane transitions reached main through #106 in signed squash `c2bb51887aa6b7b87a6d016946f8d3714e775378`. Both public store write paths passed the transition tests on macOS. The 39 write cases and 25 restart cases passed again after restoring the pre-migration backup. The previous reader refused schema v2 and reopened the restored v1 receipt. [Cody’s final review](https://github.com/OpenCoven/psyche/pull/106#pullrequestreview-6176675516) · [Native recovery on the squash](https://github.com/OpenCoven/psyche/pull/106#issuecomment-7390033863) · [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47187285527) · [Store acceptance](https://github.com/OpenCoven/psyche/issues/87)

The signed Coven registration candidate `29d26346abf89b933986ce9531e4c8de96027257` cleared the first #98 gate. The signed probe with `--require-pair-registration` verified creation, readback and exact replay after restart with zero pair attempts and zero host entries. The original installed baseline refused registration, and the single-worker control recovered its original receipt at one attempt and one host entry. The Psyche runtime and Coven automation owners now own installed acceptance with two separately enrolled workers. Verify the digest worker's narrowed read grant, the verifier's empty external capability and scope sets, one entry per worker on the original attempt, and restart recovery of both original results and the signed aggregate with fresh admission disabled. [Registration evidence](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7396962422) · [Enrollment decision](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401030940)

[@BunsDev](https://github.com/BunsDev) owns the active program. This snapshot incorporates the #83 and #88 deliveries. Each milestone ends when its observable gate passes. [Roadmap control and handoff](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7081646023) · [Original phased plan](https://github.com/OpenCoven/psyche/blob/dcd932ee6a5235a838615e1fc21ad8a83efb0093/docs/ROADMAP.md)

BunsDev deferred inbound surface events for the first Build profile. The installed receipt-binding canary remains reproducible. When Build selects a real inbound adapter, pin its revision and invocation and test the valid 1 MiB event, malformed actor and locator, and oversize event. [Profile decision and canary results](https://github.com/OpenCoven/psyche/issues/13#issuecomment-7369720066)

## Repository consolidation

The #108 audit at main `89214ba35d67317bc9c2d13e4a003effb4146a19` counted 28 linked worktrees, 38 local topic branches, 49 origin topic branches, and 37 tracking refs in unconfigured namespaces. The repository maintainer owns delivery of the lifecycle controls under #112. Each lane owner decides whether to continue, transfer, or release their exact tip. The cleanup gate is a passing live inventory within the current limit of 15 linked worktrees, 32 local topic branches, 48 origin topic branches, and zero stray tracking refs, with a verified recovery manifest for each retirement. [Lifecycle standard](WORKTREE-LIFECYCLE.md) · [Hygiene issue](https://github.com/OpenCoven/psyche/issues/108) · [Protected implementation](https://github.com/OpenCoven/psyche/pull/112)

Psyche’s owner-local reader shipped in #101 and the Coven subscriber shipped in #1884. On macOS arm64, installed Psyche `3accdd39908f33bb922a3d2aea8aa51ccc1ef143` and Coven `d30ec240883cbe810667be8a583c5ab9e593b429` resumed sequences 1–3 across restart. Foreign and expired cursors preserved the checkpoint, and explicit reset recovered the same prefix. With Coven stopped, Psyche verified the original signed receipt. Independent host counts were 0 before dispatch, 1 after dispatch and 1 after recovery. Both predecessor compatibility controls passed. [Subscriber delivery](https://github.com/OpenCoven/coven/pull/1884) · [Delivered replay and rollback evidence](https://github.com/OpenCoven/psyche/issues/97#issuecomment-7433961399)

| Pending lane | Owner and dependency | Next acceptance gate |
|---|---|---|
| [#98 two-worker integration](https://github.com/OpenCoven/psyche/issues/98) | BunsDev and the Coven, Threads and Psyche runtime owners | The [delivered protected profile](#2026-12-06-protected-two-worker-delivery) passed installed proposal, single-use approval, expiry, withdrawal and matched restore on disposable state. [Scenario 12](#2026-12-06-active-lane-interruption-on-the-delivered-pair) passed on the delivered pair. [Authenticated terminal worker failure](#2026-12-10-terminal-worker-failure-on-the-delivered-pair) passed on the delivered pair, closing [#120](https://github.com/OpenCoven/psyche/issues/120). [#99](https://github.com/OpenCoven/psyche/issues/99) tracks cancellation and containment of a surviving worker. |
| [#99 cancellation and ambiguity](https://github.com/OpenCoven/psyche/issues/99) | Coven automation and the Psyche runtime and worker-host owners | Per-assignment worker admission is delivered in #153 and Coven #1885. The exact-attempt stop [passed on the delivered pair](#2026-12-11-worker-admission-on-the-delivered-pair) before the host challenge, between the workers and against the terminal write, with the original counts preserved. Worker timeout and a lost effect reply [passed on the same pair](#2026-12-11-worker-timeout-and-lost-effect-reply-on-the-delivered-pair) ([#154](https://github.com/OpenCoven/psyche/pull/154)). The stop of a running worker, delivered in Coven [#2049](https://github.com/OpenCoven/coven/pull/2049) and Psyche [#182](https://github.com/OpenCoven/psyche/pull/182), [passed on later merged pairs](https://github.com/OpenCoven/coven/issues/2015#issuecomment-7768435413). Still due: containment of a worker that outlives its host ([#19](https://github.com/OpenCoven/psyche/issues/19), [Coven #804](https://github.com/OpenCoven/coven/issues/804)), and independent direct and orchestrated certification for row 20 ([Coven #858](https://github.com/OpenCoven/coven/issues/858)). |
| [#157 working roles](https://github.com/OpenCoven/psyche/issues/157) | BunsDev, with Coven's side in OpenCoven/coven#1999 | Catalog v2, the lane ledger, the `coven.psyche.role-catalog.v2` profile and its runtime are on main. The [installed canary](#2026-12-12-working-role-canary-on-the-merged-pair) passed on the merged heads of both repositories. [#169](https://github.com/OpenCoven/psyche/pull/169) orders working-role claims against parent closure. [#157 closed](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657631193) after installed verification of the fix. Any further role, grant or verdict rule needs the owner's approval before code. |
| [#127 orchestration roles](https://github.com/OpenCoven/psyche/issues/127) | BunsDev | M0–M5 are recorded. The [installed canary](#2026-12-11-role-catalog-canary-on-the-delivered-pair) passed on the delivered pair, with Coven's side in OpenCoven/coven#1981. [#127 closed](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7627619946) after #158 delivered the M5 record. Catalog v1 pins only the digest and verifier roles. A further role needs a cited flow and the owner's approval of its key and grant ceiling. |
| [#107 retention report](https://github.com/OpenCoven/psyche/pull/107) | Psyche runtime, Coven #1889 and Compass #163 owners | Agree producer and Compass pins and qualify the supported installed evaluator. The retained-reader baseline verified the reference receipt while the mission stayed reconciling. The evaluator must accept the reference and retain the unresolved lost-acknowledgement control at one host entry each. |

## Progress site milestones

Follow the [local build and refusal checks](PROGRESS-SITE.md#reproduce-the-local-preview) to reproduce the progress artifact. The next delivered-pair milestone belongs to Cody once Coven #1923 lands. Rebuild its delivered producer and the #129 consumer, then repeat the authenticated terminal-failure and three mismatch interruption cases. The runner owner must reconcile #131’s G2 evidence with main and obtain a new protected source receipt. [Runner owner handoff](https://github.com/OpenCoven/psyche/pull/131#issuecomment-7470382993) · [Delivery ledger](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173)

The 5 December local build passed all 11 renderer tests. Seven pages loaded at desktop and mobile widths. The page checks delivered SHAs against main, lists current PR heads and owners, and marks outdated or unavailable evidence. BunsDev owns protected delivery of the renderer and the decision to host it. Before publication, confirm the deployed revision and reproduce a previous snapshot restore. [Browser and live-snapshot receipt](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7434115250) · [Live queue](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173)

| Milestone | Depends on | Proposed owner | Acceptance |
|---|---|---|---|
| Documentation preview | Linked handoff and queue evidence | Nova | Starting at AGENTS.md, a fresh reader finds one delivery and its proof, one qualified head, and one blocker with its owner and next test. |
| Generated site | Accepted preview and field mapping | Nova | A local build renders the three sections from pinned inputs. A changed head invalidates qualification and an unavailable ledger produces an explicit unknown state. |
| Publication | Reviewed generator and BunsDev’s hosting decision | BunsDev | At the approved URL, verify the displayed source revision, refresh time, and receipt links. Rehearse restoring the preceding published snapshot. |

The [progress site plan](PROGRESS-SITE.md) defines the first page and its inputs. The milestone for publication requires a separate decision on hosting and deployment.

## Delivered foundation

The repository has a contributor entrypoint, eight-crate map, pinned toolchain, risk manifest, bootstrap and fast/full checks. The roadmap owner closed the readiness foundation after the crate map and squash verification landed. Contributors can run the local checks from the README. Historical G2 evidence remains tied to its original source and run. [Readiness closure](https://github.com/OpenCoven/psyche/issues/10#issuecomment-7117976476) · [Contributor commands](../README.md) · [Historical G2 evidence](G2-EVIDENCE.md) · [Current scope and attestation](G2-SCOPE-EVIDENCE.md)

The experimental adapter-lifecycle v2 producer landed at `dcd932ee6a5235a838615e1fc21ad8a83efb0093`. Build #601 merged at `43a9c178d94dd02c2217e577c03c8c753c265656` with producer source `9bf09b9c42e53fc38a15c7824db4f38aadb67a41` and archive SHA-256 `411932cffa050e0c73f29dac57f7b7b6b12a14e434cf76d616cf9efe37eccda3`. On that Build revision the offline canary passed 32 cases and 49 controls, including lost acknowledgement, restart and rollback for the instrumented native handler. The supported desktop workflow through approval, receipt and restart remains open on #13 (tracked on Build under [Build #253](https://github.com/OpenCoven/psyche-build/issues/253), a child of [Build #201](https://github.com/OpenCoven/psyche-build/issues/201)). Distribution, live product activation and stable profile support remain separate gates. [Merged producer](https://github.com/OpenCoven/psyche/pull/51) · [Delivered Build pin](https://github.com/OpenCoven/psyche-build/blob/43a9c178d94dd02c2217e577c03c8c753c265656/protocol-fixtures/psyche-lifecycle/v2/pin.json) · [Qualification](https://github.com/OpenCoven/psyche/issues/13#issuecomment-7648405519)

The first Psyche-issued Build receipt-binding verifier landed in #59 at `31a36edec7a7e5897df8d7121e16420e87727e89`. #62 landed at `f07d513eef1c093b6b145cdde4560d8a4d235763` and provides experimental offline executables for five targets from source `557c579ed19f97e4177d4a6760e183eab1df11b2`. The five native jobs exercised signed verification and refusal cases. Build merged #606 at `dfd4b3cf2f06c7d415e647f778f007c6042fdbba`. Its canary pinned the macOS arm64 and Linux x64 archives and exercised ten offline observations on each native host. This canary uses test signer policy. Production signer provisioning, stable distribution and live Build activation still require owner decisions. [Merged verifier](https://github.com/OpenCoven/psyche/pull/59) · [Experimental kit](https://github.com/OpenCoven/psyche/pull/62) · [Artifact IDs and digest pins](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7158435048) · [Build kit canary](https://github.com/OpenCoven/psyche-build/pull/606)

The contributor guide and ownership controls landed through #21 and #24. #58 delivered event-specific G2 verification. #25 qualified the separate delivery-readiness status and verified effective branch enforcement on an ordinary PR. [Blocked and eligible revisions](https://github.com/OpenCoven/psyche/pull/67) [Contributor guide](../CONTRIBUTING.md) · [#21](https://github.com/OpenCoven/psyche/issues/21) · [#24](https://github.com/OpenCoven/psyche/issues/24) · [#58](https://github.com/OpenCoven/psyche/issues/58) · [#25](https://github.com/OpenCoven/psyche/issues/25)

[#50](https://github.com/OpenCoven/psyche/pull/50) delivered canonical vectors for sixteen record kinds. [#70](https://github.com/OpenCoven/psyche/pull/70) delivered the experimental Draft 2020-12 intent schema at `7c2fffa74552f6228cffb7853cf30210d42b91ad`. [#71](https://github.com/OpenCoven/psyche/pull/71) delivered schemas for the other fifteen kinds at `d5d5ed7c3077d70114504192d1512580bfde07d8`. The combined corpus exercises 1,541 cases. The Rust decoder enforces parser and semantic rules beyond structural validation. [Intent validation boundaries](protocol/INTENT-SCHEMA.md) · [Record-schema qualification](protocol/RECORD-SCHEMAS.md) · [Delivered test results and G2 evidence](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7255767550)

## First executable task

BunsDev chose to retain the current protected delivery process. The dedicated Psyche-only App is reserved for a future cutover. When activation resumes, BunsDev will choose the operator, durable host, token broker and pause window. The selected operator will test a live transfer, stale-grant withdrawal and competing-actor refusal. [Owner decision](https://github.com/OpenCoven/psyche/issues/80#issuecomment-7369700118)

PR #31 delivered five-host package qualification. PR #88 delivered receipt-store compatibility at `872b5259ae06c50936b1cb80df78c4a50c877443`. Its signed child passed the native reader matrix and the delivered main passed all required checks. [#31 package squash](https://github.com/OpenCoven/psyche/commit/070f8c74357c1d78bfbcc59745034c1b48b028ec) · [#88 native results](https://github.com/OpenCoven/psyche/actions/runs/47045198588) · [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47048647108)

PR #83 delivered the owner-local daemon restart controls at `6f00bbc8ba5f0f730f87b4e35f5ec9ee76861a1e`. Cody tested the final head on a disposable daemon. The controls check one direct invocation across restart and preserve a missing receipt as unresolved. #93 and Coven #1879 own the separate authenticated cross-process flow. [Delivered probe](https://github.com/OpenCoven/psyche/pull/83) · [Authenticated runtime consumer](https://github.com/OpenCoven/psyche/issues/93)

The #89 preview originally scheduled #95, #85 and #86 in that order. #95 delivered the retained-package cold-read checks and closed #92. The archive-only prerelease can still be edited. BunsDev retains both original ZIPs under their recorded digests, and the packages remain experimental. The qualified native readers verified those digests and refused corrupted inputs before installation. #85 subsequently delivered the experimental lease records. The live queue identifies the current owner and next gate. [Experimental package decision](https://github.com/OpenCoven/psyche/issues/14#issuecomment-7370280284) · [Archive retention](https://github.com/OpenCoven/psyche/issues/92) · [#95 verification](https://github.com/OpenCoven/psyche/pull/95#issuecomment-7373942208) · [#85 verification](https://github.com/OpenCoven/psyche/pull/85#issuecomment-7376089345) · [Live queue](https://github.com/OpenCoven/psyche/issues/9)

From an extracted native package replay archive, follow the [two-set installation and rollback instructions](../STATE.md#start-here). Verify the installed binary digests, the wrong-integrity refusal and the retained receipt across restart and downgrade.

## Reproduce the experimental consumer

The owner kept identity snapshot, intent and surface event experimental. Start in a clean checkout with the README quick start. With the locked dependencies cached, run the producer corpus offline. [Publication decision](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7277786828)

```sh
cargo test --offline --locked -p psyche-core --test intent_schema --test record_schemas -- --nocapture --test-threads=1
```

Run `cargo test --offline --locked -p psyche-test-support --test first_build_profile` for the shipped standalone verifier, including distinct parse, schema, decoder and raw-byte digest refusals. [Consumer test suite](../crates/psyche-test-support/tests/first_build_profile.rs)

The kit carries fourteen vectors and excludes `surface_effect` and `delivery` while row 13 is held. The producer and kit results cover different boundaries. The first profile defers inbound surface events. The four ingress observations resume when Build identifies a real adapter. [Owner decision](https://github.com/OpenCoven/psyche/issues/13#issuecomment-7369720066)

[#68](https://github.com/OpenCoven/psyche/pull/68) delivered the experimental kit and #75 verification-history integration at `1c643e9c5ddba1bf7f70a7069cfc5fc1a8e11e06`. The squash tree matches signed evidence child `5b0f78a4130a74b0ce5a8d726d7c0b0335f8e750`. The archive records the producer revision used to build it. Preserve that source pin when verifying a downloaded kit. Download the native archive for the host, verify the outer and inner digests against its independent pins, and extract it in a clean downstream checkout. For example, macOS artifact `15315287011` (target `aarch64-apple-darwin`) from producer `8171409485b1affb5024d6a71964a627154e844b` has outer ZIP SHA-256 `9506bd422daa0e20d89327df14997466aa09f85c9015554b165bb138b11998a5` and inner tar.gz SHA-256 `359bc6baf5d670a44a1580780636294e04095f938686b14cd530d1de6a9a6520`. From the extracted root, pass the pinned producer SHA as `SOURCE`, its target triple as `TARGET` and a file outside the kit as `RECORD`. To reproduce the accepted case, copy `vectors/psyche.intent.v1.json` to that file byte for byte.

```sh
./bin/verify-profile . --source "$SOURCE" --target "$TARGET" --intent "$RECORD"
```

The exact intent vector exits 0 with `intent_verified`. Adding an unknown field exits 1 with `intent_schema_rejected`. Changing the first letter of `requested_outcome` from `R` to `r` leaves the structure valid and exits 1 with `intent_digest_mismatch`. All three verdicts preserve `redispatch: false`. Use the platform executable and matching archive from the same producer run. BunsDev owns the six publication decisions, including the serialized refusal vocabulary and whether to ship the experimental receipt verifier while row 13 is held. Stable publication and production signing require separate approval. [Owner decision queue](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7161453586) · [Offline consumer transcript and pins](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7257836870) · [Five native archives at producer `8171409`](https://github.com/OpenCoven/psyche/actions/runs/46274155999) · [Consumer instructions at that revision](https://github.com/OpenCoven/psyche/blob/8171409485b1affb5024d6a71964a627154e844b/profiles/first-build-profile/CONSUMER.md)

## Remaining milestones

| Owning issue | Prerequisite | Next deliverable | Observable exit criterion |
|---|---|---|---|
| [#12 ownership and compatibility](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214) | First-profile producer assignments and four owner decisions | Map each historical rebind guarantee to a current producer, version, canary and denial. Return held row 11 with authenticated containment evidence and row 13 with #59 verifier and downstream evidence for owner approval. | The owner accepts each supported row against executable evidence. Identity changes on unmapped routes stay blocked. Emergency and deprecation procedures earn support through rehearsal. |
| [#11 experimental publication](https://github.com/OpenCoven/psyche/issues/11) | Approved producer rows from #12 | Completed on the verified #86 squash. The first-profile kit retains its own scope. | The retained five-row evidence covers experimental representations, generated vectors, parity and denials. [Publication receipt](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7378964648) |
| [#98 two-worker integration](https://github.com/OpenCoven/psyche/issues/98) | Delivered #104–#106 store rules and the signed Coven registration candidate | The runtime and automation owners qualify separate worker enrollment and scope. | Observe one entry per worker on the original attempt, then recover both results and the signed aggregate after restart with fresh admission disabled. [Registration evidence](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7396962422) · [Enrollment decision](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401030940) |
| [#13 Build reference client](https://github.com/OpenCoven/psyche/issues/13#issuecomment-7119170255) and [Build #253](https://github.com/OpenCoven/psyche-build/issues/253) (child of [Build #201](https://github.com/OpenCoven/psyche-build/issues/201)) | #11 prerelease verifier and profile, #12 binding policy | Use the passing offline lifecycle and receipt-binding canaries from merged Build #601 and #606 as the baseline. Qualify the authoritative native outcome and issuer provisioning, then exercise the reversible desktop adapter and persistence migration. | The native flow preserves protocol IDs alongside local IDs, rejects unsupported evidence, retains the original receipt, and demonstrates desktop restart/resume and rollback at recorded pins. |
| [#18 typed Coven automation](https://github.com/OpenCoven/psyche/issues/18) | Coven #855 delivered the schema. Coven #857 and #858 own live authority, receipts and certification. Use the pinned profiles from [Familiar Contract #17](https://github.com/OpenCoven/familiar-contract/issues/17) and [Threads #29](https://github.com/OpenCoven/coven-threads/issues/29). [Upstream gates](https://github.com/OpenCoven/psyche/issues/18#issuecomment-7079100073) | Qualify the final delivered pair against the bounded installed canary. The signed candidates passed the read-only digest, changed-correlation and withheld-result cases across restart. Coven owns the remaining admission and key-lifecycle recovery proofs. [Paired results](https://github.com/OpenCoven/psyche/issues/18#issuecomment-7370036537) · [Producer recovery](https://github.com/OpenCoven/coven/issues/1879#issuecomment-7370037845) | Retain the signed authority and receipt bytes and verify them in the daemon across concurrent recovery and restart while preserving the original identity. |
| [#19 process-attempt lifecycle](https://github.com/OpenCoven/psyche/issues/19) and [Coven #804](https://github.com/OpenCoven/coven/issues/804) | #12 fence decision and authenticated evidence from each resource owner | [#72](https://github.com/OpenCoven/psyche/pull/72) requires fresh admission after a fence in the test models. The [#20 consumer model](https://github.com/OpenCoven/psyche/pull/20) reopens the consumer journal and verifies one transition with zero dispatches. The graph-owning host still owes authenticated containment of surviving children and dispatched tools, plus exact replay after the issuer restarts. | The host issues a fence only after every acting resource is contained. Unknown attempts stay blocked and each new dispatch requires fresh admission. |
| [#9 broader lifecycle](https://github.com/OpenCoven/psyche/issues/9) | Proven #11–#13 profile and relevant #18/#19 runtime evidence | Qualify lease issue/expiry/revocation/renewal, approvals and invalidation, action/receipt transitions, cancellation acknowledgement, artifact retention and cross-surface recovery. | Each consequential action has one durable identity across disconnect and restart, and each path yields correlated terminal evidence or an explicit unresolved outcome. |
| [#14 governance and release](https://github.com/OpenCoven/psyche/issues/14) | Delivered contributor controls and enforced main checks, plus a pinned downstream reference flow for release rehearsal | At `f07d513`, [the settings readback](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7160000378) found zero effective main rules, all three merge methods enabled and private reporting enabled. The subsequent enforcement exercise confirmed the selected policy. Use the [#31 native replay](../STATE.md#start-here) to install two unpublished coherent sets on five actual hosts, detect a skipped optional companion through the launcher, and reopen the retained verified and quarantined databases. [Artifact and host receipts](https://github.com/OpenCoven/psyche/issues/14) Release owners retain the support policy, signed provenance, migration and emergency rehearsals. [Contributor controls](https://github.com/OpenCoven/psyche/issues/24) · [Delivery enforcement](https://github.com/OpenCoven/psyche/pull/67) | Required checks and private reporting work on the intended surfaces. A pinned client verifies signed metadata, checksums, SBOM and provenance, and a clean install and rollback pass on claimed platforms. |

The owner retired production Telegram delivery. The standalone local agent and its identity and session binding remain with Coven under [#1238](https://github.com/OpenCoven/coven/issues/1238) and [#1237](https://github.com/OpenCoven/coven/issues/1237), subject to the [#1230 real-daemon gate](https://github.com/OpenCoven/coven/issues/1230). [December 10 decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7583409402) · [Producer assignments and remaining decisions](PROTOCOL-OWNERSHIP.md)

## Metrics

| Metric | Target |
|---|---:|
| Active repo has root agent entrypoint and manifest | 100% |
| Clean-clone bootstrap success on claimed platforms | 100% |
| Stable records with schema and canonical vector | 100% |
| Stable transitions with positive and denial vectors | 100% |
| Unknown/widened inputs that fail closed | 100% |
| Required consumer canaries pinned immutably | 100% |
| Consequential effects with durable receipt/recovery state | 100% |
| Contract releases with migration and rollback guidance | 100% |
| Ambiguous canonical ownerships | 0 |
| Stable identities derived from implementation-local IDs | 0 |

## Tracking and closure

GitHub issues own public outcomes and acceptance gates. Pull requests own reviewable slices. Immutable artifacts and retained test/runtime evidence own completion claims.

A child issue closes only when its evidence is linked. The roadmap issue closes only after a successor release/maintenance mechanism is explicit.

## Checking the producer and consumer pins

On the #84 tree, verify the eighteen vectors from `crates/psyche-core/tests/fixtures/vectors/` with `shasum -a 256 -c SHA256SUMS`. The expected SHA-256 of the raw intent vector is `8ef6700f6d72a7666b57cc051342bc04491c47782f73950cc60fb2666071f5ed`. Use the generator documented in that directory for any fixture change and retain the protected-change evidence. [Delivered vector index](https://github.com/OpenCoven/psyche/blob/32814a6278cb028768e8f0f5171b915067237968/crates/psyche-core/tests/fixtures/vectors/SHA256SUMS) · [Protected-change attestation](G2-ATTESTATION-SCOPE.md#updating-the-protected-surface)

PRs #28 and #60 closed after #68 delivered their work. The [publication inventory](protocol/PUBLICATION-INVENTORY.md) matches the final #28 revision `1985f24b92314c10b673e85204da71f4abecac05` byte for byte. The [publication surface](protocol/PUBLICATION-SURFACE.md) differs from the final #60 revision `f70630b79abfc2e68290092617a73faac7d18abd` in one row. That row includes the experimental ADR 4 receipt-binding component from #59 and keeps row 13 on hold. The earlier five-target run built producer `435dc53576d3674700bf6a063c4c01a4f5fcdf25`. The downstream transcript above exercises the later producer `8171409485b1affb5024d6a71964a627154e844b`. [Inventory PR](https://github.com/OpenCoven/psyche/pull/28) · [Publication surface PR](https://github.com/OpenCoven/psyche/pull/60) · [Earlier native run](https://github.com/OpenCoven/psyche/actions/runs/46243262068)

For #13, follow the receipt binding from the schema and binding tests in #59 to the experimental kit delivered in #62 at `f07d513eef1c093b6b145cdde4560d8a4d235763`. Run `cargo test --locked -p psyche-test-support --test build_receipt_binding` on Psyche. The five producer jobs built macOS and Linux arm64/x64 and Windows x64 from `557c579ed19f97e4177d4a6760e183eab1df11b2`. Build’s canary at `c3ac7b715cabc848061bf65f5f47c2adfee4cc4b` pins the outer ZIP and inner archive digests for macOS arm64 and Linux x64 and exercises ten offline observations per host. Those fixtures landed in Build at `dfd4b3cf2f06c7d415e647f778f007c6042fdbba`. The Build owner controls adapter adoption, restart and rollback qualification, and live activation. Stable publication and production issuer provisioning require their own owner decisions. [Binding and fixtures](../profiles/build-receipt-binding/README.md) · [Kit verification](../profiles/build-receipt-binding/KIT.md) · [Five-target producer](https://github.com/OpenCoven/psyche/actions/runs/45585485992) · [Consumer pins](https://github.com/OpenCoven/psyche-build/blob/c3ac7b715cabc848061bf65f5f47c2adfee4cc4b/protocol-fixtures/psyche-receipt-binding/pin.json) · [Consumer run](https://github.com/OpenCoven/psyche-build/actions/runs/45585879454)
