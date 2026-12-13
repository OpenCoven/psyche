# Psyche project state

## 12 December 2026 working-role canary checkpoint

Issue #157's first working roles are on main in both repositories: Psyche `d1114141815f1fb4d6ffedca282bf21af34a962a` and Coven `758aa1195a45a7a9c2e97c896dddfc30dcfd4afd` (OpenCoven/coven#1999). Catalog v2 pins `implementer` and `reviewer` beside the two catalog v1 roles. Under `coven.psyche.role-catalog.v2` an implementer's result settles only with a review of that exact proposal by a different enrolled worker.

| Slice | PR | Squash |
|---|---|---|
| Role definitions and vectors | #159 | `bd511c9b` |
| Catalog v2 pin | #160 | `f009df3a` |
| Lane ledger with store-enforced separation of duties | #164 | `e78e3a86` |
| Profile admission and result check | #165 | `24478c62` |
| Runtime, two lanes over the lane ledger | #166 | `d1114141` |

On the merged pair, an approved proposal settles and a rejected one settles only as `review_rejected`. The implementer's result with no review, with itself twice, as a self-approval and with the opposite verdict never settles. A self-review, an unknown role and a widened grant are each refused with a structured denial and enter no lane. A result whose dispatch reply was lost recovers on its original execution, attempt and assignments after restart with fresh admission disabled. A catalog v1 receipt settled by the previous pair, Coven `5c2766e414a9091608933af39d1534710fa39db5` and Psyche `8105c80c0ce8a57cfad936cf03a6a9b6727ac697`, verifies byte for byte on the merged pair. [Canary record](docs/ROADMAP.md#2026-12-12-working-role-canary-on-the-merged-pair)

The owner decided the role scope, the carrier profile, the separate lane ledger, the deterministic verdict and every new name and value before any code. [Proposal and decisions](https://github.com/OpenCoven/psyche/issues/157)

The review is deterministic: the reviewer approves exactly when the proposal is not empty. The implementer reads only the signed input, and the reviewer has no grant. The installed runner is `qualify_review.py`. [Runner instructions](profiles/authenticated-automation/README.md#qualify-the-working-roles-on-the-installed-pair)

The installed canary used the runtime from #166. Its receipt path requires both retained results, but a direct store caller could close the parent between the reservation check and lane commit. The working-role store now holds the parent writer lock through the lane commit. A competing receipt or continuation must wait, and a parent already closed refuses the claim. The legacy pair store is unchanged. [Finding](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7631137383) · [Runtime trace](https://github.com/OpenCoven/psyche/pull/166#issuecomment-7648404697) · [Store fix](https://github.com/OpenCoven/psyche/pull/169)

A second session repeated the canary on the same pair with its own builds, and observed both sides of the reviewer's result commit. [Independent canary](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7649106236) · [Commit boundary](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7649714510)

[#157 closed](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657631193) after the [six installed cases](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657260452) and [ten additional controls](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657264666) passed on `aff3d90908da2b596171436baf4dac5cec10d1a6` with Coven `758aa1195a45a7a9c2e97c896dddfc30dcfd4afd`. The precise kill point between terminal lane commit and read-back remains unobserved. Any further role, a wider grant or a verdict that depends on judgement needs the owner's approval before code.

## 11 December 2026 worker timeout and lost effect reply checkpoint

Rows 17 and 18 passed on the delivered pair, Coven `a352c8c3025bf25e21b1672e784856521d2bf884` and Psyche `9f82ac9b2395fabb800e90148a5e9e6d90979a45`. A verifier that outlived its worker deadline after entry left the original attempt `indeterminate` at `[1,1]`, with no receipt and no reassignment, past the grant and run deadlines, across restart and after complete restore with fresh admission disabled. A committed effect whose reply was lost refused every generic retry and a second request. It settled once, from the original result on the original attempt. [Record](docs/ROADMAP.md#2026-12-11-worker-timeout-and-lost-effect-reply-on-the-delivered-pair)

Next: Val approved the narrowed row 15 contract (termination evidence for a worker that already entered) on 11 December. It awaits implementation: Coven delivery first, then Psyche delivery and installed qualification. Only an authenticated termination row permits a `cancelled` settlement after entry. On the tested pair a stop after entry stays `CANCEL_PENDING`. [Owner decision](https://github.com/OpenCoven/psyche/issues/99#issuecomment-7629639649)

## 12 December 2026 Cave observation profile checkpoint

The experimental Cave observation kit, `psyche.experimental.cave-observation.v1`, is published at producer revision `c2fed26d6fcfd6485e771a2c7ce30228b47de391`, the final head of #142, whose tree equals the delivered squash `40fc98dac3efbce6b446b1f2fbbf118d36904eaa`. The workflow retained one archive for `aarch64-apple-darwin` and one for `x86_64-unknown-linux-gnu`. Each passed the intact check and all seven fail-closed controls on its hosted target, and all six vector digests equal `SHA256SUMS` at that revision. [Publication record](docs/ROADMAP.md#2026-12-11-cave-observation-kit-publication) · [Issue record](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7629606846)

The kit is experimental, unsigned and not a release. It grants conformance scope only and carries no transport. Both Actions artifacts expire on 9 March 2027. A rebuild on another host did not reproduce the runner binary, so the pinned archive bytes are the hosted ones. The consumer guide tells Cave to keep them with its own fixtures. On 12 December 2026 the owner left retention to Cave, so Psyche creates no release. [Owner decision](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7646059838)

The pins went to Cave in one comment. [Handoff](https://github.com/OpenCoven/coven-cave/issues/6703#issuecomment-7629619639)

#161 delivered this record at `e70b38ef41643c6aa08f4f52346e78ca3c4477a5`, and the owner closed [#138](https://github.com/OpenCoven/psyche/issues/138) on 12 December 2026. Cave vendors the pin in slice 2 of coven-cave#6703 before the artifacts expire. Row 17's approval interaction, reconnect, cursor resumption and duplicate-reply handling stay deferred. [Closure](https://github.com/OpenCoven/psyche/issues/138#issuecomment-7648248725)

## 11 December 2026 role-catalog canary checkpoint

Issue #127's M5 passed on the delivered pair, Coven `a352c8c3025bf25e21b1672e784856521d2bf884` and Psyche `9f82ac9b2395fabb800e90148a5e9e6d90979a45`. Coven's side of M4 is OpenCoven/coven#1981 at `fadb57dcc49da7818b10e0510f54f5b8408400f1`: Coven signs the catalog pin and each declared `familiarRestriction`, and validates `psyche.automation.role-catalog-result.v1` against an admitted set it recomputes.

On the delivered pair, both role-catalog lanes are admitted and settle with a verified receipt. An owner stop holds before entry, between the lanes and against a racing completion. A killed terminal write stays `indeterminate`. A result whose dispatch reply was lost recovers on its original execution, attempt and role assignments after restart with fresh admission disabled. Receipts settled by the previous pair, Coven `1deb1286c551868ec17d27bb4d912406b597eff4` and Psyche `c58d2f70acffc3a4848c177a1620f19c1066d4de`, verify byte for byte on the delivered pair. [Canary record](docs/ROADMAP.md#2026-12-11-role-catalog-canary-on-the-delivered-pair) · [Issue record](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7623390049)

The owner decided:
- M5's new role is the digest and verifier running as catalog-admitted role assignments, with no catalog v2;
- the lost acknowledgement is the recovery case for a committed result. A kill between the terminal commit and the read-back is not qualified for this profile.

[Role and baseline](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7613731239) · [Recovery case](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7622103427)

The installed runners are `qualify_role.py`, `qualify_role_interrupt.py` and `qualify_m5_upgrade.py`. The #99 lane wrote the role-catalog lane in `qualify_role.py`. [Runner instructions](profiles/authenticated-automation/README.md#qualify-the-role-catalog-pair-on-the-installed-pair)

[#127 closed](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7627619946) after #158 delivered the M5 record. Catalog v1 pins only the digest and verifier roles. #157 delivered the separately approved working roles in catalog v2.

## 11 December 2026 worker admission checkpoint

The delivered pair is Coven `a352c8c3025bf25e21b1672e784856521d2bf884` (OpenCoven/coven#1885) and Psyche `9f82ac9b2395fabb800e90148a5e9e6d90979a45` (#153). The earlier pair, Coven `671a99a61e63d10343e804970bc9c21597e37d09` and Psyche `c58d2f70acffc3a4848c177a1620f19c1066d4de`, remains the rollback target and reads the delivered pair's receipts.

Each worker assignment of a pair needs its own live admission from the producer, decided under the gate that serializes the owner's stop. A stop for the exact attempt that commits first keeps the next worker out. Before the host challenge the stop answers `cancelled` with no entry. Between the workers the verifier never enters. A stop that commits after a worker entered stays `CANCEL_PENDING`, and the execution stays `indeterminate` until the original result is retained. All 14 installed cases passed on the delivered pair, including the three interruption cases, terminal worker failure and rollback. [Worker admission record](docs/ROADMAP.md#2026-12-11-worker-admission-on-the-delivered-pair)

Between #153 and Coven #1885 the delivered pair admitted no fresh pair execution, because Coven main did not answer the admission request. That gap is closed.

Next for [#99](https://github.com/OpenCoven/psyche/issues/99): worker timeout and a lost effect reply are in [#154](https://github.com/OpenCoven/psyche/pull/154). Terminating a worker that already entered needs a host termination record, which is an open contract decision on #99.

## 10 December 2026 orchestration roles checkpoint

Psyche's side of issue #127 through M4 is on main. Each PR merged at its exact G2 evidence head, with all 10 required checks and Delivery readiness passing:
- PR #137: catalog v1, at `93c262cce27b2012ce27d09600b5be4bc42608f0`;
- PR #144: pure role-assignment admission, at `cddd8aa91ef5ccaca346c1ad1e3e6e5127a374e9`;
- PR #145: the role host store, at `cac0acccf4e3e18bf3252e84d22f8b978e5aa601`;
- PR #149: admission of the experimental `coven.psyche.role-catalog.v1` profile (M4a), at `5ae8901e8444f6e364b267ddced108057fcce79f`;
- PR #150: verification of signed role-catalog packets (M4b-1), at `9ef5a9f627d64c84f11b69b14a2b980b55e117d9`;
- PR #151: runtime enrollment, binding and dispatch of role-catalog workers (M4b-2), at `c58d2f70acffc3a4848c177a1620f19c1066d4de`.

Admission intersects every authority bound with the role ceiling and returns sorted structured denials. `automation-role-host.sqlite3` binds one admitted set per execution and rebinds the original after a restart. Its trigger refuses separated roles sharing an enrollment, even without the resolver. A role-catalog packet runs only when the owner's `psyche.automation.role-catalog.v1` enrollment equals the signed one. Its first admission binds the admitted set before either lane enters, and recovery reads only that original binding. Its result has its own profile, `psyche.automation.role-catalog-result.v1`, which commits the catalog and admitted-set digests. The two-lane pair host database, records and results are unchanged. [M3b delivery](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7544902277) · [Store CHECK decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7544891811) · [M4b-1 delivery](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7572737868) · [M4b-2 delivery](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7575440628)

PR #147, which took over #146, cleared the yanked serde 1.0.229 at `54a85a3721dfdebe7256d8b87299967ab0f0adf4`. [Delivery](https://github.com/OpenCoven/psyche/issues/146#issuecomment-7554840994)

BunsDev owns M4 and its Coven side, OpenCoven/coven#1964. The owner decided:
- the carrier is a new opt-in profile, `coven.psyche.role-catalog.v1`;
- Coven signs each worker's `familiarRestriction`, and only `"unrestricted"` is accepted;
- every admission refusal is `grant_denied` at the packet boundary;
- packet acceptance (M4b-1) and runtime binding and dispatch (M4b-2) ship as separate PRs;
- a role-catalog result has its own profile, `psyche.automation.role-catalog-result.v1`.

[Carrier](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7551248811) · [Familiar bound](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7551750612) · [M4b shape](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7553204078) · [Result](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7559560506)

Until Coven sends `familiarRestriction` and validates the new result, every live role-catalog request is denied. M5, the installed canary with restart recovery, follows the Coven side.

## 10 December 2026 terminal failure checkpoint

The delivered pair is Coven `7c49d9e947ea84bbe359628b04fc30929d3e9fc2` and Psyche `40fc98dac3efbce6b446b1f2fbbf118d36904eaa`. The earlier pair, Coven `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` and Psyche `c59fede55b8de0967f6e2214af1b13d0f7a45ef5`, remains the rollback target and still reads its own receipts.

Scenario 5 passed on the delivered pair. One authenticated verifier failure with a retained digest success settles the original attempt as `failed` with a signed receipt that names no failure class. Both outcomes, the failed dependency, the entry counts and the receipt verify after restart and complete restore with fresh admission disabled. Missing, crossed and uncommitted evidence stays `indeterminate`. [Terminal failure record](docs/ROADMAP.md#2026-12-10-terminal-worker-failure-on-the-delivered-pair)

Scenario 12 and the protected profile were qualified on the earlier pair, and the three interruption cases passed again on this one. [Interruption record](docs/ROADMAP.md#2026-12-06-active-lane-interruption-on-the-delivered-pair)

Next: #120 is closed. #98 has no open scenario row. Cancellation and containment of a worker that survives its host is [#99](https://github.com/OpenCoven/psyche/issues/99).

## 7 December 2026 delivery checkpoint

PR #132 shipped role ownership at `1db26cc2aa74a4d55add822fb438186b2c05dabb`. Its four main-push workflows passed. The terminal-failure consumer shipped at `1bbf021f5d51fa1504944323d80b22f336e8a1be`. Coven #1923 still awaited delivery at the 03:02 UTC checkpoint. Cody owns the authenticated failure, restart, restore and interruption replay after the producer lands. [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47735438181) · [Producer](https://github.com/OpenCoven/coven/pull/1923) · [Candidate commands](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7461552615)

The owner approved closure of #121, #130, #133 and #134. All four had zero changed files at the recorded heads and their branches survived closure. The live ledger records each exact tip. Build the local progress page and run its changed-head and unavailable-input controls using the progress-site guide. [Live ledger](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173) · [Local progress preview](docs/PROGRESS-SITE.md#reproduce-the-local-preview)

## 6 December 2026 qualification checkpoint

The terminal failure consumer #129 is on main at `1bbf021f5d51fa1504944323d80b22f336e8a1be`. The delivered pair that both installed profiles have run on is Coven `4c7138264b3e3f17348b8c955bf958bcb1bc53e9` and Psyche `c59fede55b8de0967f6e2214af1b13d0f7a45ef5`. Its protected two-worker profile is qualified on disposable state. [Delivery record](docs/ROADMAP.md#2026-12-06-protected-two-worker-delivery)

Scenario 12 passed on that delivered pair. Psyche killed before the verifier lane's terminal commit reopens the same execution, claims, entries and worker attempt and stays `indeterminate` with no second entry. Killed after the commit, it recovers both results and the aggregate, and the signed receipt verifies after restart and complete restore. [Interruption record](docs/ROADMAP.md#2026-12-06-active-lane-interruption-on-the-delivered-pair)

Scenario 5, authenticated terminal worker failure, is half delivered. BunsDev approved the contract on #120 and amended the failed receipt outcome so it names no failure class. The Psyche consumer #129 landed at `1bbf021f5d51fa1504944323d80b22f336e8a1be`. The Coven producer is Coven #1923 at signed candidate `84f935cdad238be036cdb5d670104923c5db454b` and has not landed. That candidate passed the installed outcome runner against the delivered Psyche, including the previous pair on the opted-in home and on a matched pre-opt-in backup. [Contract and candidate record](https://github.com/OpenCoven/psyche/issues/120) · [Psyche consumer](https://github.com/OpenCoven/psyche/pull/129) · [Coven producer](https://github.com/OpenCoven/coven/pull/1923)

Next for #98: BunsDev merges Coven #1923. Rebuild both delivered commits, repeat `qualify_outcome.py` and the three `--expectation mismatch` interruptions, and record sources, executable digests and transcripts on #98 and #18. Then close #120. Coven #1923 reached the head of the merge queue on 7 December and was removed when the dependency audit began failing for every Coven change on two new `serde_json` advisories (Coven #1950). It is not requeued behind that failure.

## 5 December 2026 delivery checkpoint

PR #116 delivered the operator replay at `3accdd39908f33bb922a3d2aea8aa51ccc1ef143`. The squash tree matches its reviewed head, and all four main-push workflows passed. [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47469748951) · [Operator demo](https://github.com/OpenCoven/psyche/actions/runs/47469748873)

PR #101 delivered the owner-local event reader at `a847a93d898b54e9ee5d944f4fb3fe904990221f`. The delivered tree matched its reviewed head, and all 11 required main contexts passed. [Delivery receipt](https://github.com/OpenCoven/psyche/pull/101#issuecomment-7424797962)

The strict live hygiene check passed after retiring the exact merged #116 origin branch. Origin topics fell from 49 to 48. The 12 linked worktrees, 28 local topic branches and zero stray refs stayed within their limits. BunsDev retained both missing registrations. [Owner release and live readback](https://github.com/OpenCoven/psyche/pull/116#issuecomment-7433794311)

Psyche’s owner-local reader shipped in #101 and the Coven subscriber shipped in #1884. On macOS arm64, installed Psyche `3accdd39908f33bb922a3d2aea8aa51ccc1ef143` and Coven `d30ec240883cbe810667be8a583c5ab9e593b429` resumed sequences 1–3 across restart. Foreign and expired cursors preserved the checkpoint, and explicit reset recovered the same prefix. With Coven stopped, Psyche verified the original signed receipt. Independent host counts were 0 before dispatch, 1 after dispatch and 1 after recovery. Both predecessor compatibility controls passed. [Subscriber delivery](https://github.com/OpenCoven/coven/pull/1884) · [Delivered replay and rollback evidence](https://github.com/OpenCoven/psyche/issues/97#issuecomment-7433961399)

## 2026-12-04 protected deliveries and installed replay

The earlier verified checkpoint `037c1869016469730d49ae6424ff15be520b0a38` includes the two-worker runtime (#114), trusted request fixtures (#100), and SDK ownership record (#96). The three signed squashes matched their reviewed trees and passed main-push qualification. The #100 fixture refused altered first-delivery bytes before either durable write. [Delivery ledger](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7422440190) · [Fixture receipt](https://github.com/OpenCoven/psyche/issues/97#issuecomment-7421913126)

Coven #1891 at `b956a8cd6f49f6ba8a916c66ca7ae1a33229356b` and Psyche #101 at `a847a93d898b54e9ee5d944f4fb3fe904990221f`, which includes the #114 runtime, demonstrated narrowed grants, one entry per worker and original receipt recovery after restart. The #98 Coven, Threads and Psyche owners still need authenticated proposal and approval consumption on the live graph. #99’s Coven automation and worker-host owners owe paired stop and containment across restart. #107’s Psyche, Coven and Compass owners owe the installed mission evaluator and agreed pins. [Delivered pair](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7427004733) · [Proposal and approval gap](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7429246660) · [Cancellation](https://github.com/OpenCoven/psyche/issues/99) · [Earlier retention candidate](https://github.com/OpenCoven/psyche/pull/107#issuecomment-7425887126) · [December 5 retention rehearsal](https://github.com/OpenCoven/psyche/pull/107#issuecomment-7433626762)

## 2026-12-03 experimental publication and store admission

PR #86 delivered the experimental task and lane projections at `323662e818fa13adf4cfe0ce04512bad572b9320`. The squash matches Cody’s reviewed tree. Main CI, all three G2 relationships, contributor qualification and Delivery readiness passed. Issue #11 closed with evidence for rows 4–7 and 15. The packages remain experimental. [Verified squash](https://github.com/OpenCoven/psyche/pull/86#issuecomment-7378956869) · [Publication receipt](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7378964648)

PR #94 landed the single-worker automation canary in signed squash `92396d457d571fb64f23f4f5bb46cd8e2ef3bf98`. Its installation and the unresolved two-worker contract are recorded separately in #98. [Single-worker delivery](https://github.com/OpenCoven/psyche/pull/94) · [Two-worker verification](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7379107159)

PR #103 landed its site search fix in signed squash `ac0864cd33b1946af623f1aa53107ea3431f90d0`. The deployed site passed 482 checks and both eight-case controls. The site owner closed #102. [Public browser acceptance](https://github.com/OpenCoven/psyche/issues/102#issuecomment-7383377325) · [482 checks and both eight-case controls](https://github.com/OpenCoven/psyche/pull/103#issuecomment-7383454402) [Site delivery](https://github.com/OpenCoven/psyche/pull/103)

Approval consumption reached main in signed squash `b711049497d7bbd30d8965020618d7beec2ad475` through #104. The signed squash passed both public store entry points and a populated backup restore on macOS. [Native replay on the squash](https://github.com/OpenCoven/psyche/pull/104#issuecomment-7385460797) · [Cody’s final review](https://github.com/OpenCoven/psyche/pull/104#pullrequestreview-6173801175) · [Verified main push](https://github.com/OpenCoven/psyche/pull/104#issuecomment-7386120870)

Lease admission and revocation reached main in signed squash `9c1fe150628b726bf3509fb0fa07cf25246b305e` through #105. On Rust 1.89.0 both generic store entry points refused direct lease writes, the typed methods admitted a lease and revocation, and the pre-write backup restored on the actual predecessor. [Native replay on the squash](https://github.com/OpenCoven/psyche/pull/105#issuecomment-7387573342) · [Cody’s final review](https://github.com/OpenCoven/psyche/pull/105#pullrequestreview-6175279997) · [Verified main push](https://github.com/OpenCoven/psyche/pull/105#issuecomment-7388410487)

Task and lane transitions reached main through #106 in signed squash `c2bb51887aa6b7b87a6d016946f8d3714e775378`. Both public store write paths passed the transition tests on macOS. The 39 write cases and 25 restart cases passed again after restoring the pre-migration backup. The previous reader refused schema v2 and reopened the restored v1 receipt. [Cody’s final review](https://github.com/OpenCoven/psyche/pull/106#pullrequestreview-6176675516) · [Native recovery on the squash](https://github.com/OpenCoven/psyche/pull/106#issuecomment-7390033863) · [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47187285527) · [Store acceptance](https://github.com/OpenCoven/psyche/issues/87)

The signed Coven registration candidate `29d26346abf89b933986ce9531e4c8de96027257` cleared the first #98 gate. The signed probe with `--require-pair-registration` verified creation, readback and exact replay after restart with zero pair attempts and zero host entries. The original installed baseline refused registration, and the single-worker control recovered its original receipt at one attempt and one host entry. The Psyche runtime and Coven automation owners now own installed acceptance with two separately enrolled workers. Verify the digest worker's narrowed read grant, the verifier's empty external capability and scope sets, one entry per worker on the original attempt, and restart recovery of both original results and the signed aggregate with fresh admission disabled. [Registration evidence](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7396962422) · [Enrollment decision](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401030940)


The opt-in authenticated automation canary under #94 and Coven #1881 recovered the original execution and signed receipt after restart. The independently counted digest host stayed at one entry after redelivery. Psyche verified the receipt from a relocated backup with Coven stopped. #97 tracks the authenticated owner-local event stream and stored cursor, using the existing signed terminal receipt. [Installed pair and reproduction commands](https://github.com/OpenCoven/psyche/issues/18#issuecomment-7277741196) · [Consumer qualification](https://github.com/OpenCoven/psyche/pull/94) · [Producer implementation](https://github.com/OpenCoven/coven/pull/1881) · [Event stream](https://github.com/OpenCoven/psyche/issues/97)

The historical installed pair stopped before worker entry and serves as the refusal baseline. Its exact source and output are retained with the later successful producer registration probe. [Historical refusal](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7379107159) · [Signed registration candidate](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7396962422)

BunsDev chose to retain the current protected delivery process. The dedicated Psyche-only App is reserved for a future cutover. When activation resumes, BunsDev will choose the operator, durable host, token broker and pause window. The selected operator will test a live transfer, stale-grant withdrawal and competing-actor refusal. [Owner decision](https://github.com/OpenCoven/psyche/issues/80#issuecomment-7369700118)

PR #31 delivered five-host package qualification. PR #88 delivered receipt-store compatibility at `872b5259ae06c50936b1cb80df78c4a50c877443`. Its signed child passed the native reader matrix and the delivered main passed all required checks. [#31 package squash](https://github.com/OpenCoven/psyche/commit/070f8c74357c1d78bfbcc59745034c1b48b028ec) · [#88 native results](https://github.com/OpenCoven/psyche/actions/runs/47045198588) · [Main CI](https://github.com/OpenCoven/psyche/actions/runs/47048647108)

PR #83 delivered the owner-local daemon restart controls at `6f00bbc8ba5f0f730f87b4e35f5ec9ee76861a1e`. Cody tested the final head on a disposable daemon. The controls check one direct invocation across restart and preserve a missing receipt as unresolved. #93 and Coven #1879 own the separate authenticated cross-process flow. [Delivered probe](https://github.com/OpenCoven/psyche/pull/83) · [Authenticated runtime consumer](https://github.com/OpenCoven/psyche/issues/93)

The #89 preview originally scheduled #95, #85 and #86 in that order. #95 delivered the retained-package cold-read checks and closed #92. The archive-only prerelease can still be edited. BunsDev retains both original ZIPs under their recorded digests, and the packages remain experimental. The qualified native readers verified those digests and refused corrupted inputs before installation. #85 subsequently delivered the experimental lease records. The live queue identifies the current owner and next gate. [Experimental package decision](https://github.com/OpenCoven/psyche/issues/14#issuecomment-7370280284) · [Archive retention](https://github.com/OpenCoven/psyche/issues/92) · [#95 verification](https://github.com/OpenCoven/psyche/pull/95#issuecomment-7373942208) · [#85 verification](https://github.com/OpenCoven/psyche/pull/85#issuecomment-7376089345) · [Live queue](https://github.com/OpenCoven/psyche/issues/9)

## Repository maintenance

The #108 consolidation checkpoint used main `89214ba35d67317bc9c2d13e4a003effb4146a19`. It counted 28 linked worktrees, 38 local topic branches, 49 origin topic branches, and 37 stray tracking refs. PR #112 carries the lifecycle standard and disposable recovery checks. Live retirement requires each lane's owner release, exact delivery proof or explicit abandonment, and an independently restored recovery bundle. The roadmap records the remaining draft decisions and identifies the owners and evidence needed. [Lifecycle standard](docs/WORKTREE-LIFECYCLE.md) · [Roadmap](docs/ROADMAP.md#repository-consolidation) · [Hygiene checkpoint](https://github.com/OpenCoven/psyche/issues/108)

## Start here

**Replay the delivered package archive.** Download `15387143068.zip` from the versioned archive release or Actions artifact `15387143068`. From an empty download directory, run `curl --fail --location --output 15387143068.zip https://github.com/OpenCoven/psyche/releases/download/receipt-reader-archives-v1/15387143068.zip`. Verify the original ZIP SHA-256 `38e28a27fabdec4f6105dfcef64fdb219ba63867882b868c31450534d1edc465` before extracting it into an empty directory. It contains both package sets from source `39dd01a4e6d93b59af7c7a6af07dc8e04b45971b`, their lockfiles, the SQLite checkpoints and the replay scripts. [Versioned ZIP](https://github.com/OpenCoven/psyche/releases/download/receipt-reader-archives-v1/15387143068.zip) · [Original Actions artifact](https://github.com/OpenCoven/psyche/actions/runs/46435610158/artifacts/15387143068) · [Package receipt](https://github.com/OpenCoven/psyche/pull/31#issuecomment-7281733409)

From the extracted directory, set `SOURCE=39dd01a4e6d93b59af7c7a6af07dc8e04b45971b` and `TARGET` to the host key (`darwin-arm64`, `darwin-x64`, `linux-arm64`, `linux-x64` or `win32-x64`). With Python 3.12 and Node/npm installed, run the following in Bash using a new work directory. The host key must match the actual machine. On Windows use the native Python launcher available on PATH.

```sh
python3 qualify-npm-set.py replay --bundle . --source "$SOURCE" --platform "$TARGET" --work ../npm-replay
```

Inspect `../npm-replay/consumer-result.json`. Both installed versions must launch from the complete lockfile with the measured binary. The wrong-integrity control must refuse launch. The original receipt remains verified at the first checkpoint, and the second retains two observations, one quarantine and zero redispatches through restart, downgrade and restoration. The Linux x64 seed job creates the two checkpoints through the installed CLIs. Each native consumer reopens both real stores. BunsDev owns support policy, release provenance and promotion. [Package PR](https://github.com/OpenCoven/psyche/pull/31) · [Current delivery handoff](https://github.com/OpenCoven/psyche/issues/9#issuecomment-7277857173)

**Experimental intent consumer.** #68 delivered the offline kit at `1c643e9c5ddba1bf7f70a7069cfc5fc1a8e11e06` after #50 delivered the canonical vectors and #70 delivered the intent schema. The signed producer passed all five native targets. A fresh contributor verified hosted macOS arm64 artifact `15315287011` with network and checkout access denied. From that extracted kit, set `RECORD` to an external copy of `vectors/psyche.intent.v1.json` and run `./bin/verify-profile . --source 8171409485b1affb5024d6a71964a627154e844b --target aarch64-apple-darwin --intent "$RECORD"`. An unknown field yields `intent_schema_rejected`. Changing only `requested_outcome` yields `intent_digest_mismatch`. All three outcomes preserve `redispatch: false`. BunsDev selected an exact experimental pin with checksums and reserved attestation for the first non-experimental release. [Publication decision](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7277786828) · [Delivered kit](https://github.com/OpenCoven/psyche/commit/1c643e9c5ddba1bf7f70a7069cfc5fc1a8e11e06) · [Main push CI](https://github.com/OpenCoven/psyche/actions/runs/46278803233) · [Archive pins and consumer results](https://github.com/OpenCoven/psyche/issues/11#issuecomment-7186554747)

**Protected delivery is enforced on main.** The maintainer activated ruleset 28073073. Readback confirmed an up-to-date PR, eleven required GitHub Actions contexts from app 15368, squash-only delivery, zero bypass actors and zero required GitHub approvals for the sole owner. Document affected-owner acceptance for R2–R4 changes. GitHub blocked ordinary PR #67 at signed candidate `586476bc71470c5575f17078d06826ff542d786e` despite green CI. GitHub then reported `clean` on the same open PR and base for signed evidence-only child `4f5008a6690cf6875c5e1cd44f820a7f7afd93ac`. The maintainer squash-merged it. For #69 the three permitted documentation changes retained the base’s passed evidence. The publisher returned success and GitHub reported `clean` at head `f6e6fa5b293cb995ec56871e9e1784eaba020b1b`. The maintainer squash-merged the guide and roadmap. The maintainer closed #25 as completed on 25 November. [Owner closure evidence](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7163409952) · [Closure verdict](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7162874093) · [Inherited delivery decision](https://github.com/OpenCoven/psyche/actions/runs/45616633419) · [Eligible decision](https://github.com/OpenCoven/psyche/actions/runs/45613467358) · [Companion PR](https://github.com/OpenCoven/psyche/pull/69) · [Rules and blocked PR readback](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7161917360) · [Guide PR #67](https://github.com/OpenCoven/psyche/pull/67) · [Candidate CI](https://github.com/OpenCoven/psyche/actions/runs/45606213856) · [Candidate refusal](https://github.com/OpenCoven/psyche/actions/runs/45608784318) · [Child CI](https://github.com/OpenCoven/psyche/actions/runs/45610349710) · [Private fallback and rollback](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7159521800)

PR #65 delivered the checker and publisher in squash `c55fb508`. Its tree matches signed implementation evidence child `78412751`. All seven CI jobs and three contributor jobs checked out that child. All 24 checks and its Vercel status passed. The delivered publisher posted success on main. [Implementation](https://github.com/OpenCoven/psyche/pull/65) · [Child CI](https://github.com/OpenCoven/psyche/actions/runs/45602731962) · [Main delivery decision](https://github.com/OpenCoven/psyche/actions/runs/45609896186)

On candidate `dcb9f64`, bootstrap, fast, 34 scope tests, 59 evidence tests and seven publisher tests passed locally. The full local gate and candidate diff whitespace check passed. Source CI and contributor qualification both passed. All seven CI checkout logs confirmed the exact source SHA. [Qualification record](https://github.com/OpenCoven/psyche/issues/25#issuecomment-7160811233) · [Contributor qualification](https://github.com/OpenCoven/psyche/actions/runs/45596497587) · [Source CI jobs](https://github.com/OpenCoven/psyche/actions/runs/45596497564)

For a clean checkout, follow the README with Rust 1.89.0 and the disposable v1 configuration. At the previous main revision `31a36ed`, the documented help command succeeded, doctor reported zero failures, status reported `observed: false` and null state, and stop returned exit 4. Locked Cargo metadata matched all eight crate paths and confirmed that config depends on core. Use the contributor guide to find the reviewer for a path, choose the public issue form, or follow the private reporting route. [README](README.md) · [Contributor guide](CONTRIBUTING.md) · [Security policy](SECURITY.md)

## Delivered on main

| Delivery | What agents can rely on |
|---|---|
| [#87 · Store enforcement](https://github.com/OpenCoven/psyche/issues/87) | Main enforces approval consumption, lease admission and revocation, and authenticated task and lane transitions. [Ordered native and hosted receipts](https://github.com/OpenCoven/psyche/issues/87#issuecomment-7379052576) |
| [#138 · Cave observation profile](https://github.com/OpenCoven/psyche/issues/138) | Cave can pin the experimental read-only kit `psyche.experimental.cave-observation.v1` at producer revision `c2fed26d6fcfd6485e771a2c7ce30228b47de391`. It grants conformance scope only, carries no transport, and its Actions artifacts expire on 9 March 2027. [Publication record](docs/ROADMAP.md#2026-12-11-cave-observation-kit-publication) |
| #61, #46, #45 | #58, #21 and #24 closed. The G2 checker rejects candidate evidence on push. The guide records first-profile ownership decisions. All 192 paths in the #45 delivery resolved to the accepted owner. The live chooser, both issue forms and automatic insertion of the five-section PR template were observed. Private reporting was checked signed out and as maintainer. A signed-in non-maintainer view remains unverified. [G2 qualification](https://github.com/OpenCoven/psyche/pull/61) · [Guide audit](https://github.com/OpenCoven/psyche/issues/21#issuecomment-7156962248) · [Contributor smoke test](https://github.com/OpenCoven/psyche/issues/14#issuecomment-7159339594) |
| #51 and #59 | Experimental lifecycle v2 and the first-profile Build receipt-binding verifier shipped. Build PR #601 remains open at `a400364d` with an experimental lifecycle pin. Stable profile publication, downstream migration and live Build activation still require their own evidence. [Lifecycle producer](https://github.com/OpenCoven/psyche/pull/51) · [Receipt-binding implementation](https://github.com/OpenCoven/psyche/pull/59) · [Build canary](https://github.com/OpenCoven/psyche-build/pull/601) |

## Open work and ownership

| Issue | Who carries the next proof and what is due |
|---|---|
| [#9 · Roadmap](https://github.com/OpenCoven/psyche/issues/9) | BunsDev coordinates the milestone sequence and keeps the existing reconciliation current as work lands. |
| [#12 · Protocol ownership](https://github.com/OpenCoven/psyche/issues/12) | BunsDev archived the signed #29 proposal and closed it. The 21-row matrix and its alternatives remain available under #12. Held rows still require their own evidence. [Archive](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7369723706) |
| [#13 · Build conformance](https://github.com/OpenCoven/psyche/issues/13) | BunsDev deferred inbound surface events for the first Build profile. The installed receipt-binding canary remains reproducible. When Build selects a real inbound adapter, pin its revision and invocation and test the valid 1 MiB event, malformed actor and locator, and oversize event. [Profile decision and canary results](https://github.com/OpenCoven/psyche/issues/13#issuecomment-7369720066) |
| [#14 · Release readiness](https://github.com/OpenCoven/psyche/issues/14) | The release owner can reproduce the five-host installation and rollback checks from the published #31 archive. It contains two unpublished npm package sets. Support windows, signed release artifacts and provenance are separate decisions. #24 supplied the contributor-file evidence. |
| [#157 · Working roles](https://github.com/OpenCoven/psyche/issues/157) | BunsDev delivered catalog v2, the lane ledger and the `coven.psyche.role-catalog.v2` profile and runtime. The installed canary passed on the merged heads of both repositories. [#169](https://github.com/OpenCoven/psyche/pull/169) orders working-role claims against parent closure. [#157 closed](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7657631193). Further roles require owner approval before code. [Canary record](docs/ROADMAP.md#2026-12-12-working-role-canary-on-the-merged-pair) |
| [#127 · Orchestration roles](https://github.com/OpenCoven/psyche/issues/127) | BunsDev recorded M0–M5. The installed canary passed on the delivered pair. [#127 closed](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7627619946) after #158 delivered the M5 record. Further roles require owner approval before code. [Canary record](docs/ROADMAP.md#2026-12-11-role-catalog-canary-on-the-delivered-pair) |
| [#98 · Two-worker integration](https://github.com/OpenCoven/psyche/issues/98) | The protected profile, scenario 12 and scenario 5 are qualified on delivered pairs. No scenario row is open. [Terminal failure record](docs/ROADMAP.md#2026-12-10-terminal-worker-failure-on-the-delivered-pair) · [Enrollment and acceptance](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401030940) |
| [#99 · Cancellation and ambiguity](https://github.com/OpenCoven/psyche/issues/99) | Worker admission and the exact-attempt stop are qualified on the delivered pair. Worker timeout and a lost effect reply follow in #154. A stop after worker entry stays pending until a host termination record exists. [Worker admission record](docs/ROADMAP.md#2026-12-11-worker-admission-on-the-delivered-pair) |
| [#18 · Automation adapter](https://github.com/OpenCoven/psyche/issues/18) | Psyche and Coven owners must qualify daemon-side adoption, correlation and restart behavior with pinned Familiar and Threads inputs. #27 delivered the local adoption fixtures. #83 delivered the direct daemon controls. The signed candidate pair retained one dispatch and an authenticated receipt across restart. The producer owner is qualifying missing host evidence, interrupted admission and key rotation. [Paired results](https://github.com/OpenCoven/psyche/issues/18#issuecomment-7370036537) · [Producer recovery](https://github.com/OpenCoven/coven/issues/1879#issuecomment-7370037845) |
| [#19 · Process fencing](https://github.com/OpenCoven/psyche/issues/19) | Each resource owner must attest that its dispatched tool or child stopped. Unknown resources remain blocked across restart until the graph-owning host has those attestations. #20 carries the model. The in-process enforcer is tracked with [Coven #804](https://github.com/OpenCoven/coven/issues/804). |

## Refreshing this handoff

Before taking an issue, compare the local checkout with remote main, read the owning issue and latest PR comments, and check who owns any active branch. PR #45 delivered #24. The overlapping PR #63 closed without merging. [Open issues](https://github.com/OpenCoven/psyche/issues?q=is%3Aissue%20is%3Aopen) · [Open PRs](https://github.com/OpenCoven/psyche/pulls) · [#63](https://github.com/OpenCoven/psyche/pull/63)

When a merge, closure or owner decision changes this handoff, update the timestamp, main SHA, affected row and evidence link together. Keep historical G2 evidence at its recorded revisions. Root `STATE.md` is absent from the manifest’s exceptions and is therefore protected. [Agent guide](AGENTS.md) · [G2 scope policy](docs/G2-ATTESTATION-SCOPE.md)
