# OpenCoven protocol ownership

The accountable owner approved the assignments and compatibility policy below for the first Build profile. Broader domain entries remain planning guidance. [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)

Last reconciled on 7 December 2026.

This document prevents implementation order from becoming accidental canonical ownership.

## Principle

A durable identity or consequential transition has exactly one canonical owner. Products and adapters may cache, project, or reference protocol state, but must not create a second source of truth.

Transport location, process identity, filesystem paths, tmux panes, worktrees, branches, provider sessions, Beads, GitHub issues, and UI selections are implementation references—not protocol identity or authority.

## Recorded Telegram boundary

The owner retired production Telegram delivery on December 10. Coven tracks the standalone local familiar agent in OpenCoven/coven#1238 and its identity and session binding in OpenCoven/coven#1237. Both depend on real-daemon conformance under OpenCoven/coven#1230. Familiar Contract owns familiar/person identity, Threads owns protected-surface authorization, Psyche owns orchestration, and Coven owns execution, adoption and fencing. [December 10 decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7583409402)

## Approved first-profile Build receipt binding

Psyche owns the versioned binding from its execution request ID and canonical request digest to the digest of Build’s exact native receipt bytes. Build owns its journal and supplies opaque task and action or idempotency references from the authoritative native path. The pinned Psyche verifier checks issuer provenance, reference correlation and both digests. Missing evidence requires recovery, ambiguity remains unknown pending reconciliation, and conflict preserves the original and quarantines the conflicting evidence. These results confer no dispatch authority. Effect-count claims require an independent witness. Stable publication and live adoption have separate approvals. [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117194956) · [Wire format and verification](../profiles/build-receipt-binding/README.md)

## Ownership by domain

| Domain | Canonical owner | Consumer relationship |
|---|---|---|
| Familiar identity and person binding | `OpenCoven/familiar-contract` | Psyche references stable familiar/person bindings |
| Protected-surface authorization decision | `OpenCoven/coven-threads` | Psyche carries and enforces the decision/constraints; it does not redefine policy |
| Orchestration task/graph/lane/attempt/delegation/delivery | `OpenCoven/psyche` | Products and runtimes implement versioned adapters |
| Orchestration role definition and assignment admission | `OpenCoven/psyche` | Coven templates pin a role profile by digest. A familiar `ROLE.md` (Familiar Contract) can only narrow the assignment. See [the role boundary](#orchestration-role-boundary). |
| Orchestration lease, approval, receipt correlation, cancellation and recovery vocabulary | `OpenCoven/psyche` | Build retains native receipt bytes. Psyche issues the request-to-receipt binding. |
| Daemon sessions, execution admission, adoption, fencing and native terminal state | `OpenCoven/coven` | Psyche carries correlated orchestration evidence through typed boundaries. The #19 graph host issues a disposition using containment evidence from each acting resource owner. |
| Runtime capability descriptors | `OpenCoven/coven-runtimes` | Psyche negotiates a pinned supported capability profile |
| Coding cockpit and local product behavior | `OpenCoven/psyche-build` | First Psyche reference client; panes/worktrees remain product-local |
| Human oversight and approval UI | `OpenCoven/coven-cave` | Renders/requests protocol state; does not infer completion |
| Public constrained client API | `OpenCoven/sdk` | Consumes an approved read/mutation profile |
| Read-only memory access | `OpenCoven/coven-memory` | Cannot become memory mutation authority |
| Documentation and compatibility ledger | `OpenCoven/coven-docs` | Generated from canonical artifacts; not a contract owner |

## Experimental two-worker automation profile

BunsDev approved `coven.psyche.two-lane-digest.v1` for the owner-local Coven and Psyche integration. Coven owns definition registration, the original occurrence and attempt, current dispatch authority, freshness and signed settlement. Psyche owns the two worker assignments, their dependency and the independently retained entry and result evidence. Familiar Contract and Threads continue to supply the original identity and authorization references. The digest worker receives `analysis.read` scoped to the signed input. The verifier receives the signed input and the retained digest through its bounded interface with empty external capabilities and scopes. [Profile and worker approval](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401030940) · [Coven authority tracking](https://github.com/OpenCoven/coven/issues/857)

Registration creates a definition only. Before a fresh pair dispatch, Coven checks the pinned Psyche executable for the exact pair profile and both worker enrollments. The signed request and descriptor bind those enrollments and their grants to one occurrence and attempt. Psyche verifies the first worker’s terminal evidence before admitting the verifier. An unsupported host refuses the pair before reservation. Existing one-worker definitions retain their original profile and reader. [Registration acceptance](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7396962422)

For rollback, disable fresh admission and retain the compatible reader and both host ledgers. The retained reader must authenticate the original aggregate, receipt and per-worker counts from the compatible backup while Coven is stopped. Interruption before the verifier leaves the attempt indeterminate until its canonical reconciliation rule permits a disposition. The installed protocol remains experimental. [Installed draft results and rollback evidence](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7401495470)

BunsDev approved `coven.psyche.two-lane-digest.v2` for the same owner-local integration. It adds a signed `expectedDigest` to the request and leaves both worker grants unchanged. Psyche owns the versioned worker outcome frame, the rule that a failure is terminal only when the runtime recomputes it from the signed request, and the aggregate that names the failed dependency. Coven owns the decision to settle. It signs its existing base receipt and authority sidecar with `disposition: failed` on the original attempt and does not retry that attempt. Every incomplete worker observation stays indeterminate for both owners. The v1 descriptor, readers and retained receipts are unchanged, and each profile is admitted only by its own enrollment. The owner amended the signed outcome to name no `failureClass`, because Coven's attempt store keeps a closed class vocabulary. The verifier's partial failure carries `expectation_mismatch`. Coven already limits every Psyche definition to one attempt. [Approved contract](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7457397826) · [Owner decision](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7459470510) · [Receipt outcome amendment](https://github.com/OpenCoven/psyche/issues/120#issuecomment-7460318953)

## Proposal and protected-step ownership

The separate opt-in profile for #98 keeps the signed Threads decision bound to its original request. For a proposal, Coven returns the immutable authenticated proposal reference. The decision can be read again after restart without creating an execution binding or admitting a worker. An ordinary permit for a proposal-safe action follows its own approved grant. [Profile decision](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7436394939) · [Existing permit control](https://github.com/OpenCoven/psyche/issues/98#issuecomment-7429246660)

For an additional protected step, Threads verifies the authority of the responding owner. Coven binds that authority to its original attempt. Psyche retains the pending graph and lane and checks the action and scope against the one-use approval. The execution host owns the observable protected operation. Restart must recover the same correlation and preserve the committed consumption and operation counts. The former digest profile and its signed receipt readers retain their existing compatibility contract. [Producer ownership](https://github.com/OpenCoven/coven/issues/857#issuecomment-7436398233)

## Orchestration role boundary

BunsDev approved this boundary on 6 December 2026. It governs the role records tracked in [#127](https://github.com/OpenCoven/psyche/issues/127). No record, schema, vector, wire format or store constraint exists yet. Each one needs its own reviewed slice. [Owner decision](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7461641773)

"Role" already means different things in three repositories, so each meaning has one owner:

| Concept | Canonical owner | What it is | What it is not |
|---|---|---|---|
| Orchestration role | `OpenCoven/psyche` | A versioned, closed definition of a position in a task graph: its input and output contract, grant ceiling, required runtime behaviors, evidence obligations, dependency and separation-of-duty constraints, cardinality and indeterminate disposition | Who performs it, how a runtime is launched, or any persona |
| Familiar role (`ROLE.md`) | `OpenCoven/familiar-contract` | A familiar-held, context-scoped identity layer that may only restrict the familiar's authority. Psyche pins it through the identity snapshot's `role_skill_digest`. [Schema](https://github.com/OpenCoven/familiar-contract/blob/main/schemas/role.schema.json) | An orchestration position or a grant |
| Runtime capability | `OpenCoven/coven-runtimes` | Behavioral flags a runtime declares, such as `stream` or `preassigned_session_id`. [Model](https://github.com/OpenCoven/coven-runtimes/blob/main/crates/coven-runtime-spec/src/capabilities.rs) | Authority. A role may require a behavior, but no behavior grants anything |
| Template binding | `OpenCoven/coven` | A harness template that pins an orchestration role profile by digest. Coven owns the template content, adapter choice and launch | A source of role definitions or grants |

In this document, *role* means the orchestration role unless it is qualified.

**Authority composition.** An assignment's effective grant is the intersection of the role's grant ceiling, the grant in Coven's signed definition descriptor, the delegation scope, the Threads decision and any restriction from the familiar's pinned `ROLE.md`. It is never a union and never broader than any of those inputs. A runtime capability is a precondition for assignment, not an input to the grant. Familiar Contract currently expresses `authority_delta.restricted` as free text with additional properties allowed. Until Familiar Contract publishes a closed restriction vocabulary, Psyche treats a restriction it cannot interpret as a structured denial rather than as no restriction.

**Proposal and admission.** A planner, human or model, may submit a proposed role graph and its assignments as a record. Psyche admits each assignment deterministically or returns a structured denial. Unknown role keys, role versions and constraint kinds are refused. A proposal confers no authority. Recovery and redispatch rebind to the original admitted assignment. A role change mid-flight is a new attempt behind the canonical reconciliation rule.

**Compatibility.** `coven.psyche.two-lane-digest.v1` keeps its descriptor, the fixed digest and verifier worker roles, the store's role constraint and its readers. A catalog expression of the pair either reproduces the v1 descriptor digest byte for byte or ships as a new profile version while the v1 readers are retained. The identifier prefix and record kind for a role definition are protected decisions reserved for the first record slice.

Threads keyring roles, such as `principal` and `protected_owner`, remain Threads authority inputs and are not orchestration roles.

Coven does not yet define harness templates. BunsDev owns Coven's template binding, tracked in [OpenCoven/coven#1964](https://github.com/OpenCoven/coven/issues/1964). Until templates exist, Coven pins a role catalog through the opt-in invocation profile `coven.psyche.role-catalog.v1`, which [the owner chose as the carrier](https://github.com/OpenCoven/psyche/issues/127#issuecomment-7551248811). The working roles `implementer` and `reviewer` use a second opt-in profile, `coven.psyche.role-catalog.v2`, which pins catalog v2 and changes no byte of the first ([owner decisions](https://github.com/OpenCoven/psyche/issues/157#issuecomment-7628110593)). Psyche owns its request, descriptor and result. Coven owns its signing and its validation of the result.

Affected owners: Familiar Contract, coven-runtimes, Coven, Threads, Psyche Build and the SDK.

## Psyche ownership

Psyche canonically owns:

- orchestration record kinds and identifier namespaces;
- task graph and execution correlation;
- lane, attempt, delegation, and delivery semantics;
- orchestration role definitions and assignment admission;
- capability/lease lifecycle;
- approval lifecycle;
- action and receipt lifecycle;
- cancellation acknowledgement and unresolved outcomes;
- orchestration rules for ambiguity reconciliation, idempotency and consuming fence evidence;
- artifact/evidence correlation;
- recovery and terminal-state vocabulary;
- canonical serialization, digest, version, and structured-denial behavior;
- adapter conformance profiles.

Psyche does not own product layout, terminal rendering, worktree mechanics, provider launch details, daemon storage internals, authorization policy, or familiar identity.

## Dependency direction

The intended release dependency is acyclic:

```text
familiar-contract ─┐
coven-threads ─────┼─> psyche protocol profile
coven-runtimes ────┤          │
coven ─────────────┘          ├─> psyche-build reference adapter
                              ├─> coven-cave oversight adapter
                              ├─> sdk constrained client
                              └─> coven-memory read-only client
```

A consumer may depend on a released Psyche profile. Psyche must not depend on a product repository's implementation to define the profile.

## Psyche Build mapping rule

Psyche Build may retain:

- pane IDs;
- tmux session/pane IDs;
- worktree paths;
- branches and commits;
- provider session IDs;
- UI selection/focus state;
- Beads and GitHub planning references.

Each may reference a Psyche ID. None may replace the Psyche ID, prove authority, or prove completion.

Migration must introduce protocol IDs alongside local IDs, maintain reversible compatibility reads, and remove duplicate local semantics only after pinned canaries prove equivalence.

## Contract-change policy

A stable contract change must include:

1. canonical owner and affected record/transition;
2. old/new version behavior;
3. positive and denial vectors;
4. unknown-major/enum behavior;
5. migration, downgrade, and rollback;
6. producer and consumer inventory;
7. immutable artifact/profile pin;
8. exact-head downstream canary results;
9. release order;
10. removal/deprecation window.

Do not merge a change that creates circular release ownership or requires a consumer's unreleased implementation to define the producer contract.

## Authority and evidence

- A decoded request is not necessarily authorized.
- A dispatched request is not necessarily complete.
- UI/process activity is not a terminal state.
- An ambiguous effect remains unknown or recovery-required until canonical reconciliation proves otherwise.
- Retained evidence identifies source/artifact digest, exact command/action, correlation IDs, result, and unavailable proof gaps.
- Evidence must be bounded and exclude protected user/project content.

## First Build profile decisions

BunsDev archived the signed revision 3 packet and closed #29 as superseded. The archive on #12 reproduces the 21 historical matrix rows and summarizes the alternatives and source lookup for the four ADRs. The signed packet contains the full rollback and emergency procedures. The accountable owner decided the following against that packet. These decisions govern the first Build profile. Stable publication, runtime certification and live client activation each need separate evidence. [Archived matrix](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7369723706) · [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214) · [Revision 3 packet and row definitions](https://github.com/OpenCoven/psyche/blob/595e715f93820305dcb1ff222d23a4954fa77dbf/docs/protocol/OWNERSHIP-DECISION-PACKET.md)

| Decision | Boundary | Remaining evidence and owner |
|---|---|---|
| Replace legacy `coven.familiar.identityRebind.v1` | Preserve Familiar/person authority. Map each historical guarantee to its producer, current contract/version, executable canary and denial. | #12 tracks prior-session survival, unresolved adoption and restart. An identity change keeps an unproven route blocked. |
| Correct the historical spec reference | Spec pin `9b07c500` is unrecoverable. The preserved Coven #1230 acceptance text and 20 October matrix retain the obligations. | Historical obligations remain open under [Coven #1230](https://github.com/OpenCoven/coven/issues/1230). The owner assigned no replacement SHA. |
| Fence a process-bound attempt | The graph-owning host issues the #19 disposition after authenticated containment evidence from every resource owner that can still act. Coven supplies evidence for its sessions. A fence resolves only the old attempt. | [#19](https://github.com/OpenCoven/psyche/issues/19) and [Coven #804](https://github.com/OpenCoven/coven/issues/804) own the in-process enforcer and surviving-resource/restart proof. Indeterminate attempts stay blocked. Fresh dispatch requires its own admission and the G2 redispatch test needs a separately reviewed change. |
| Bind a Build receipt to a Psyche request | Psyche issues a versioned binding from request ID and canonical request digest to the exact native receipt bytes’ digest. Build keeps the bytes and supplies opaque task/action or idempotency references. The pinned verifier checks issuer provenance and both digests. | [#11](https://github.com/OpenCoven/psyche/issues/11) owns wire format, distribution and verification. [#13](https://github.com/OpenCoven/psyche/issues/13) owns the native canary. Missing means unknown/recovery, ambiguity stays unknown until reconciliation, and conflicts preserve the original and quarantine the conflicting evidence. None permits dispatch. Effect counts require independent evidence. |

Producers are approved for rows 1, 2, 4–9, 15 and 16. Row 4 excludes rebind. Row 9 gives Coven authority over sessions, execution admission, adoption, fencing and native terminal state. Rows 5–7 need released representations. Rows 11 and 13 return for owner approval with fence and receipt-binding evidence respectively. Rows 10, 12, 14 and 17–21 are deferred. A later decision approved row 17's read-only observation half; see [read-only Cave observation](#read-only-cave-observation). The policy requires an exact immutable pin and rollback. Emergency and deprecation procedures remain proposed until exercised. [Decision and row dispositions](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7117320214)

Psyche #12 and Coven #1230 track the producer evidence for deferred rows 12 (cancellation acknowledgement and unresolved outcomes) and 14 (result and artifact binding). Row 11 returns to the owner with an authenticated fence from the graph host under #19 and Coven #804. Row 13 returns with receipt-binding verifier and downstream evidence. [Producer handoff](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7277848353) · [Fencing gate](https://github.com/OpenCoven/psyche/issues/19)

The merged experimental lifecycle producer and Build's pinned native canary provide evidence for their exercised fixture paths. The released receipt-binding verifier, stable consumer profile and live Build activation remain open. The roadmap lists the exact producer and consumer pins, owners, prerequisites and acceptance gates. [Roadmap](ROADMAP.md)

## Repeated finite checks under one accepted identity

Psyche #202 adds the optional `psyche.finite-subject.v1` constraint to the existing finite intent. Coven owns the active definition, grant, identity ledger, exact dispatch registration and current authority. Before dispatch, the owner constructs `OwnerSubject` independently from that state, pins the full principal with audience as before, and sets the familiar term to `OwnerSubject::pin()`. The accepted intent commits to the complete subject, including the identity bundle, ledger generation and applicable restrictions. The identity snapshot uses the ledger root as its familiar ID and must match the declaration and principal. The owner's identity revision identifier stays distinct from the Psyche snapshot revision.

For each observation, the owner checks the exact binding ID and digest against the authenticated dispatch target, principal, active ledger generation and policy. It supplies the original packet and full embodiment digests in `Mapping` alongside the exact registration. It independently reopens the current state and supplies no current mapping after pause, retirement, revocation, missing authority or loss of that correlation. Psyche verifies the signed terminal and host records, compares the signed stable fields and assesses the full registration. A changed grant, definition, identity, checker or restrictions requires explicit revision handling. A fresh signed embodiment alone can never establish acceptance. Restoration still requires a strictly later applicable match.

Negotiate this profile only when both sides support it. Existing agreements keep their exact familiar pins. Earlier readers cannot match the new domain-separated pin against an ordinary embodiment. On rollback, stop submitting the new profile and retain its records as history. Never remove the constraint from an accepted intent. The installed canary is `repeated_subject_requires_a_fresh_owner_mapping_for_each_embodiment`. No consumer pin, scheduler, live registration, repair permission or client authority changes here. Coven #2151 still owns adoption. Threads, Cave and Psyche Build receive no new authority.

For [read-only rehearsal](REHEARSAL.md#rehearsing-under-a-repeated-finite-subject), Psyche can compare two independently authenticated checks under this same subject. Coven supplies a separate retained and current mapping for each check. The supervisor owns the measurements. This Rust comparison produces a proposal only. It changes no wire format, enrollment, client permission or grant.

The optional [historical observation](REHEARSAL.md#retaining-a-historical-observation) binds a supervisor sample to the existing signed invocation key. Psyche retains its registration under the open reservation and seals it against the original checker terminal. The host owns the measurements and underlying interruption trace. Coven retains admission, accounting and current authority. The internal reader provides no current mapping, spending authority or application path.

## Owner-local authenticated automation

Coven owns the online permit, occurrence fence, attempt, signed invocation, live host-admission challenge response, base receipt and signed terminal evidence. For a pair execution Coven also owns the decision to admit or withhold each worker assignment, serialized with its durable owner stop. Psyche asks once per assignment, enters a worker only under that assignment's signed permit, and never treats a withheld or unanswered request as entry or as success. After an owner stop commits, Coven may sign one `coven.psyche.worker-stop.v1` stop of the running worker. Psyche owns verifying it, terminating and reaping the worker and committing the termination row it reports as `worker_terminated`. Coven owns settling the attempt from that report. [Stop a running worker](../profiles/authenticated-automation/README.md#stop-a-running-worker) · [Coven #2015](https://github.com/OpenCoven/coven/issues/2015) [Worker admission](../profiles/authenticated-automation/README.md#admit-each-worker-assignment) · [Psyche #99](https://github.com/OpenCoven/psyche/issues/99) · [Coven #1882](https://github.com/OpenCoven/coven/issues/1882) Psyche owns the unique mapping to a local execution and verifies the result against its independent digest host ledger. The operator pins the producer key out of band. The optional v1 profile affects the paired Coven and Psyche candidates. [Psyche #93](https://github.com/OpenCoven/psyche/issues/93) · [Coven #1879](https://github.com/OpenCoven/coven/issues/1879) · [Verification and rollback](../profiles/authenticated-automation/README.md)

Psyche owns the owner-local automation event query, stream identity, bounded pages, event sequence and cursor epoch. Coven verifies each page against the authenticated attempt, owns its durable acknowledgement and retains terminal authority through its separately signed receipt. Roll back the subscriber before the Psyche reader. The existing digest and receipt profiles can still reopen the same evidence on both versions. [Event profile and compatibility](../profiles/authenticated-automation/README.md#read-the-authenticated-event-stream) · [Cross-repository qualification](https://github.com/OpenCoven/psyche/issues/97)

Coven owns the authenticated decision to issue approval or close a never-approved request. Coven retains the signed approval and matching Threads consent before requesting the host reservation. Psyche owns the durable reservation on the original protected step and the evidence of whether its effect was applied. A closure must identify the same pending request and both original read-only results. An issued approval with an unknown worker outcome keeps the parent unresolved across restart. [Abandoned consent contract](https://github.com/OpenCoven/psyche/issues/123)

## Read-only SDK conformance

BunsDev admitted the experimental first Build intent vector at Psyche `070f8c74357c1d78bfbcc59745034c1b48b028ec` for read-only SDK conformance. The admitted bytes have SHA-256 `8ef6700f6d72a7666b57cc051342bc04491c47782f73950cc60fb2666071f5ed`. Psyche’s verifier produces the result and denial code. The SDK observes them and preserves `redispatch: false`. A public SDK API or execution authority requires a separate decision. [Owner admission](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7284554730) · [Pinned producer instructions](https://github.com/OpenCoven/psyche/blob/070f8c74357c1d78bfbcc59745034c1b48b028ec/profiles/first-build-profile/CONSUMER.md)

From SDK revision `58443cc8f19787118ce57683fbc2fc186fcad075`, the recorded consumer command is `corepack pnpm@10.34.0 run conformance:psyche-compass`. That consumer builds its kit from the admitted Psyche revision and checks the original bytes, changed bytes, an incompatible schema version and a missing familiar snapshot reference. The separately archived arm64 verifier from producer `8171409485b1affb5024d6a71964a627154e844b` verified the same vector bytes. [SDK qualification receipt](https://github.com/OpenCoven/sdk/pull/363#issuecomment-7284637590)

## Read-only Cave observation

BunsDev split row 17 on 7 December 2026 and approved its observation half for a read-only subset. Cave may decode and render `psyche.graph.v1` as the task projection, `psyche.graph_node.v1` as the lane projection, `psyche.execution_binding.v1`, `psyche.recovery.v1`, `psyche.approval.v1` and `psyche.approval_response.v1`. It reads them at one exact pin through Psyche's canonical schemas and verifier. The states are those of the [task and lane projection](../profiles/task-lane-projection/README.md). The decision adds no kind, prefix, field, state or daemon IPC, and `psyche.approval_consumption.v1` stays outside the subset. [Owner decision](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7475644843) · [Proposal and row 7 conditions](https://github.com/OpenCoven/psyche/issues/12#issuecomment-7474725852)

The profile is `psyche.experimental.cave-observation.v1`. It is experimental, and Cave pins its manifest, artifact digest, producer revision and vector digests. Signing is reserved for the first non-experimental release. Cave shows a refused record as unavailable and never guesses the nearest known state. Cave's own IDs follow the projection's native-ID rule. They may reference a Psyche ID and never replace one. [#138](https://github.com/OpenCoven/psyche/issues/138) owns the profile and its publication.

The decision grants conformance scope only. Decoding, rendering or verifying a record grants no dispatch, retry, cancellation, approval or completion, and Cave writes no Psyche record. How Cave receives live records is a separate decision. Row 17's approval interaction stays deferred, together with reconnect, cursor resumption and duplicate-reply handling. Before Cave submits an approval response, it needs:

- an authenticated response path that follows [proposal and protected-step ownership](#proposal-and-protected-step-ownership);
- a disposition for each remaining row 7 gap;
- consume-once, stale-authority, widened-scope, expiry and duplicate-reply canaries;
- the reconnect and physical-device evidence row 17 requires;
- a separate owner decision.

### Opt-in familiar placement (#204)

[Ordered roles v1](https://github.com/OpenCoven/familiar-contract/blob/9fdb90e7fa32d3a3c1eea6d1b5b2459c35335750/schemas/ordered-role.v1.schema.json) owns the closed vocabulary. Coven resolves and signs an owner-authorized choice separately from each stable enrollment. Psyche independently validates the signed membership projection and refuses both Supreme roles and self-review before dispatch. The implementation uses catalog v2 under a new invocation profile, with no changes to IdentitySnapshot v1. A role label cannot expand authority. Production activation and broader Order eligibility remain outside this experiment.

The [placement qualification](../profiles/authenticated-automation/README.md#placed-review-pair) covers the deterministic implementer and reviewer. A real identity provider must attest to canonical IDs, content and revocation. The isolated owner fixture does not enable delegated selection or establish real-world reviewer independence.
