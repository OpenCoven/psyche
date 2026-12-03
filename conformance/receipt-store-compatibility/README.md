# Receipt store compatibility

SQLite retains the SQL that created each table. Historical Windows builds embedded CRLF line endings in the three receipt table definitions. Canonically packaged builds embedded LF. The repaired reader accepts either complete form. It leaves an existing store in its original format, and fresh receipt stores use LF. Unknown objects, mixed line endings, changed constraints and damaged receipt histories remain integrity failures.

## Reproduce with installed launchers

Use the two installed launchers for the host. For an earlier Windows package from artifact 15364037023, select `crlf`. For a Windows package from artifact 15364834615 or an LF-only POSIX build, select `lf`. The current launcher must contain the compatibility repair.

```sh
python3 conformance/receipt-store-compatibility/replay.py replay --earlier "$old_launcher" --earlier-format "$old_format" --current "$fixed_launcher"
```

The runner checks the uncompressed SHA-256 of each historical checkpoint and uses fresh directories for upgrade and downgrade. Separate launcher processes reopen each store. It compares the registration, original receipt digest, effective decision, ordered observations, quarantine count and redispatch result to the retained observations. An incompatible reader must return exit 5 with the database integrity diagnostic and preserve the data. The restore exercise uses a checkpoint the earlier launcher has successfully opened. Five populated negative controls cover mixed table forms, a single altered line ending, a weakened constraint, a missing observation and a damaged receipt. Both show and history must refuse each case and preserve the database.

## Roll back an installation

Before upgrading, save a consistent checkpoint, record its hash and test the intended older launcher against a disposable restoration. Keep the post-upgrade store and its SQLite sidecars together. If the older reader refuses that store, use the repaired reader to inspect its later observations. To return to the earlier installation, restore its compatible pre-upgrade checkpoint into a new private directory. That checkpoint contains observations only through the backup time. The operator is responsible for reconciling later observations before resuming writes.

```sh
python3 conformance/receipt-store-compatibility/replay.py restore --checkpoint "$before_upgrade" --into "$fresh_directory" --reader "$old_launcher" --verification-id "$verification_id"
"$old_launcher" --config "$fresh_directory/psyche.toml" verification show "$verification_id"
```

The command uses SQLite’s online backup API, including committed WAL frames. It checks the named registration through the selected installed reader on a disposable copy, then writes the restored database and its local inspection configuration into a new destination directory. A reader refusal leaves the requested destination uncreated. In the macOS rehearsal, the main SQLite file still contained one observation while the WAL held a second committed observation. The restore recovered both in LF and CRLF stores, including the original receipt and the subsequent denial. [WAL and refusal results](evidence/restore-rehearsal.json)

Keep the preserved newer state available for reopening with the repaired reader. A compatible backup or a compatible reader is necessary for recovery.

## Fixture provenance

The Linux x64 verified and quarantined checkpoints are the original database bytes in [artifact 15364037023](https://github.com/OpenCoven/psyche/actions/runs/46391520744/artifacts/15364037023). Its ZIP SHA-256 is `a97c6942f1a25eebfa8b1413b86f6b0d922eb59b05760705a1ba8ca20d26c6d8`. The LF registration checkpoint was produced on macOS arm64 by that artifact’s installed `d5d5ed7c3077d70114504192d1512580bfde07d8` launcher through `verification submit`. The expected histories come from the archived macOS launcher’s public history view and the original seed manifest.

The three Windows checkpoints were written on a disposable Windows 11 ARM64 guest using the historical x64 Windows writer compiled from `786076b22c6ccd648d920660c7c74ffb2d8126ad` with Rust 1.89.0. The historical Windows CLI refused file-backed submission on this platform. On an existing registration, supplying no evidence paths and an unavailable verifier appended one denied observation with code `verifier_unavailable`. The command exited 5. Repeating it preserved the database bytes, and the original receipt and quarantine count survived restart. The witness used the public store API with the canonical golden request, context, signer policy, receipt, binding and signature. It registered the request, appended the explicit decision for the verified case, and appended a conflicting observation for the quarantined case. These cases exercise storage of supplied verifier decisions. The receipt rows and stored bytes in both populated Windows checkpoints match the corresponding Linux data. Only the three table definitions use CRLF.

To reproduce the writer, materialize the historical revision with `core.autocrlf=true` in a disposable checkout, check that its receipt schema file has CRLF, and copy `producer/historical.rs` to `crates/psyche-store/src/bin/issue79_witness.rs`. Build with `cargo build --locked --release --target x86_64-pc-windows-msvc -p psyche-store --bin issue79_witness`. Supply canonical Git bytes for `crates/psyche-coven/tests/fixtures/execution-request-launch.json` as `request.json` and the five files under `profiles/build-receipt-binding/golden` in the same input directory. Run the executable once per fresh private output directory using the arguments `OUTPUT INPUT registration`, `OUTPUT INPUT verified` and `OUTPUT INPUT quarantined`. Compare receipt rows and definitions after checkpointing. SQLite file digests for the retained samples are in `replay.py`.

Cody independently replayed the archived Windows x64 executables on Windows 11 ARM64 with x64 translation, and replayed the archived Linux and macOS readers. The original hosted failure used Windows x64. The retained report identifies executables, targets, command outcomes, negative controls, compatible backup restorations and the signed development revision. [Historical reader evidence](evidence/historical-readers.json)

## Native x64 qualification

The native workflow verifies #31’s delivered squash, its passing main-push CI and the pinned package archive before building the repair. It executes the installed launchers on Windows Server 2022 x64 and Ubuntu 24.04 x64, compares receipt rows and definitions for fresh LF and adopted CRLF stores, and retains the measured repair wrapper and companion for an independent replay. The report records the public store API’s explicit fixture decisions separately from installed CLI submission, denial and retry. [Delivery pins](delivery-pins.json) · [Qualification workflow](../../.github/workflows/native-receipt-readers.yml)

## Recover the original reader packages

BunsDev maintains the two original ZIPs in the archive-only prerelease `receipt-reader-archives-v1`, tagged at the delivered #31 squash. The release’s asset IDs, original Actions artifact IDs, byte lengths and SHA-256 digests are pinned by the downloader. The historical assembly uploaded its packages successfully before the original Windows consumer failed. The delivered producer and main-push receipts remain part of verification. [Retained assets and digests](https://github.com/OpenCoven/psyche/releases/tag/receipt-reader-archives-v1) · [Retention decision](https://github.com/OpenCoven/psyche/issues/92)

From a clean checkout with Python 3.12 and authenticated, read-only GitHub CLI access, use a fresh output path. The downloader verifies the original producers, delivered tree, main-push G2 evidence, release tag and both assets. It publishes the ZIPs and their common `provenance.json` after verifying both complete downloads.

```sh
dir=conformance/receipt-store-compatibility
python3 -B "$dir/download_packages.py" --pins "$dir/delivery-pins.json" --archive-source release --historical --out archives
```

The native workflow uses the retained source on fresh Windows and Linux runners. It denies original Actions artifact requests, alters one byte of the downloaded historical ZIP to prove refusal before installation, then downloads both original ZIPs into a new directory and runs the installed reader/store matrix. BunsDev can recover from loss of a release asset using the retained original bytes and digests. Replacing a release asset changes its numeric ID and requires a reviewed pin update. While the Actions artifacts remain available, select `--archive-source actions` with a new output path to verify the original transport. The GitHub workflow-run and job metadata used for provenance must remain available with either transport.
