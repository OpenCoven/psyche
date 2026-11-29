# Reproduce the first Build profile’s identity snapshot correlation

This #11 canary exercises the #60 proposal for the Psyche-owned snapshot using signed conformance records published by Familiar Contract. It checks the delegated-execution vector and a genuine direct-session vector for the same familiar, principal and revision. The direct-session vector passes the supplier verifier but fails the independently pinned Psyche binding context. The final test passes the local snapshot through the shipped Draft 2020-12 schema and Rust decoder.

## Prepare once

Use a Psyche checkout with its pinned Rust toolchain and locked Cargo dependencies cached by `./scripts/agent-bootstrap`. Use Node and npm with the following upstream revision and its locked dependencies available locally. These setup commands require network access on an empty machine.

```sh
git clone https://github.com/OpenCoven/familiar-contract.git /path/to/familiar-contract
git -C /path/to/familiar-contract switch --detach 93f486cf9e7b66f7f3a49131fbcfd003dd9da8ac
(cd /path/to/familiar-contract && npm ci --ignore-scripts --no-audit --no-fund)
```

## Verify offline

```sh
profiles/identity-snapshot-proof/qualify.sh /path/to/familiar-contract
```

The command exports the validator, schemas, lockfile and test vectors from the pinned Git object into a temporary directory, installs the locked dependencies from the local npm cache, and cleans up on exit. Local changes to the supplier checkout do not enter the proof. A missing commit, uncached dependency, broken signature, failed schema or decoder check, missing focused test, or unexpected correlation outcome exits nonzero.

Both upstream bindings must pass Familiar Contract’s verifier with their published detached bundle and separately supplied ledger. Both use the signer name `authority:oak`, with a different synthetic Ed25519 key pair per upstream vector. The canary pins each vector’s public-key fingerprint independently before comparing binding context. The expected outcomes are `pinned_delegated_binding: snapshot_fields_correlated`, `valid_direct_session_substituted: binding_context_mismatch`, and `snapshot_field_mismatch` for each of six individual changes. The Rust test must report one passed test. [Pinned upstream fixtures and verifier](https://github.com/OpenCoven/familiar-contract/tree/93f486cf9e7b66f7f3a49131fbcfd003dd9da8ac/tests/conformance/embodiment-bindings)

The canary also changes each verifier expectation separately while keeping the verified delegated binding intact. Replacing only the expected binding digest, target type or target ID must produce `binding_context_mismatch`.

## Evidence boundary

The checked-in snapshot fixes the expected familiar root, principal, positive lineage position, identity declaration digest, resolver version and resolution time independently of the supplied record. This fixture compares revision 3 with lineage position 3. Familiar Contract permits genesis position zero, while Psyche v1 requires a positive revision. The separate binding digest and execution target distinguish the delegated binding from the valid direct-session binding when all six shared values agree. Psyche v1 has no field for that signed binding digest or target. This profile keeps the expected binding outside the snapshot.

The snapshot ID, familiar home ID and four remaining digest fields are local synthetic data. The supplier identity bundle contains component declarations and a bundle digest. It does not establish Psyche’s file, identity, soul or role-skill digest preimages. Familiar Contract and Psyche owners must agree on that projection, genesis revisions and retention of the independent binding context before stable publication. The fixtures describe a past decision under synthetic test keys. Live trust, current authority and Build activation remain with the respective owners. The canary performs no dispatch or persistence. Reverting this test-only profile restores the prior evidence set without a migration.
