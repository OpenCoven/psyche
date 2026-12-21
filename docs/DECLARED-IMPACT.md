# Rechecking visible orchestration work

The read-only Rust consumer in `psyche_runtime::impact` works with retained Graph, GraphNode and Evidence documents. It does not publish a graph endpoint. The caller must first obtain an authorized manifest from the owner. Pin the graph version, policy revision, principal, exact familiar snapshot and only the visible node revisions and permitted relationships. Both endpoints being visible cannot authorize a link. Never build a manifest from client-supplied node names. A changed policy or revision requires a new projection.

Use `captured_root` only for an input association already attested by the capture owner. It validates the visible consumer, evidence commitment, attempt, size and exact original bytes. A content match alone cannot establish a read. The caller retains the source and capture provenance. Never pass corrected bytes in place of the original snapshot.

Give `declared_impact` the known changed roots, explicitly requested work and depth bound. It follows visible declarations in breadth-first order with canonical tie breaking. Each root has no predecessor. The other records name one shortest predecessor. Shared descendants appear once. Waiting approvals come first, followed by requested work and then items for inspection. Page the same result in memory and discard it when its authority or snapshot changes.

The hard limits are 128 visible nodes and 8,192 permitted edges. Each node consumes the same worst-case 1 MiB input allowance regardless of hidden links. Only one decoded node is processed at a time. A stale or excessive manifest produces no result. A depth-limited traversal marks its coverage. Even at full depth, missing declarations, hidden paths, source corrections and inferred associations remain outside this view. Do not use the absence of a path as proof of independence. A client must never see raw node dependency lists through this consumer.

Run `cargo test --locked -p psyche-runtime --test impact` for reopen, overlap, cycles, mixed visibility, pinned evidence and input substitution. The controlled fixture has six true downstream items. Four are reachable by declaration. An explicitly captured copy gives five. The fragment remains missing. The fixture asserts that Linux and artwork are excluded.

This consumer creates no record, performs no correction and grants no work. The authoritative memory graph and correction sequence remain with OpenCoven/coven#1952 and follow-on integration. Rollback removes this consumer with no data migration.
