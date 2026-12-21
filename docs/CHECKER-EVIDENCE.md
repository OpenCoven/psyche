# Reopening a digest check

The Rust consumer in `psyche_runtime::automation::checker` reads the existing signed two-worker digest v2 profile. Use `reopen` with the installed configuration and bounded terminal bytes. It authenticates the original packet and terminal, reopens the reservation and both host observations, reconstructs the signed result and compares the canonical terminal against the retained one. Missing local evidence, an unretained terminal and a conflicting signed replacement all prevent a finding. There is no fallback to adoption or receipt import.

## Trusted inputs

Before worker entry the producer must pin the current signed packet and accepted scope together. The packet digest covers its canonical request, invocation and execution binding. The principal digest covers the canonical array of audience and full principal object. Familiar and worker digests cover the complete signed familiar object and worker enrollment respectively. Hash the exact target bytes for the artifact. The accepted digest criterion is the signed expected digest.

The producer-side correlation delivered by OpenCoven/coven#2010 authenticates the original v2 activation, signed packet, attempt and retained receipt without granting fresh authority. The owner must still supply the independently accepted agreement, scope, criteria, target revision, dependency vector and freshness commitments. At settlement join the original execution, receipt ID and complete canonical terminal digest to the same registration. Never backfill these fields from the observation being assessed. The v2 packet alone cannot establish a maintained agreement.

Use `Historical::assess` only against an independently resolved registration, current authorized scope and trusted owner time. Pass no scope after authority withdrawal or loss of checker eligibility. The latest selected packet fences an older attempt even if the criteria have stayed constant. Age starts conservatively at the signed decision because the signed settlement may arrive much later than the worker read. The exclusive freshness boundary and any time before settlement refuse current evidence.

## Interpretation and recovery

A match establishes only the digest criterion for the pinned input. A mismatch supplies one repeatable correlation key for that agreement and evidence. The key cannot dispatch or consume a grant. A failed read, missing context or stale window cannot imply a regression or success. Recheck eligibility at use and obtain separate current execution admission before new work. Keep the original terminal and both ledgers for offline recovery. Removing this reader needs no schema rollback.

Run the installed-worker integration test on macOS from a clean checkout.

```sh
cargo test --locked -p psyche-cli --test automation unix::checker_finite::checker_requires_preexisting_unchanged_evidence_and_applicable_owner_context -- --exact
```
