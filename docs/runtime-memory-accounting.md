# Session memory admission

**Archival pre-split accounting contract.** This document describes the retired
arena/workspace reservation implementation. Preserve it as design and forensic
evidence only; verify any current memory claim against the post-split `r-core`
heap and `r-runtime` host layer before relying on it.

Post-split status: `r_runtime::embed::RResourceLimits`
(`crates/r-runtime/src/host/values.rs`) configures
`PureSession::set_resource_limits` (mapping `0` to unlimited/`None` for
`max_alloc_bytes` and `max_arena_nodes`), and
`PureSession::resource_limits()` returns `PureResourceLimits`. The retired
`RSession::memory_usage()` method is replaced by
`PureSession::arena_stats()` (returning `PureArenaStats { active_nodes,
retained_bytes }` from `heap.live_count()` and `heap.payload_bytes()`) and
`PureSession::payload_bytes()`. `Heap::reserve_workspace(bytes)` ->
`WorkspaceCharge` (`crates/r-core/src/heap/pressure.rs`) remains the
reservation mechanism used by `PureSession::reserve_canvas`,
`PureSession::record_scene`, `gnuser.rs`, `regex/`, `vfile.rs`, `rbg1`, and
`graphics/state.rs`.

`RResourceLimits.max_alloc_bytes` admits arena backing and registered native
workspaces against one original-session ledger. `RSession::memory_usage()`
reports arena bytes, workspace reservations and their sum. A reservation must
exist before the host allocates its buffer and remain alive while that buffer
is retained. `try_resize` checks the current limit and other allocations before
changing its charge; rejection preserves the old charge. Shrinking and dropping
release only the original session's bytes. Guards are thread confined and do not
keep the interpreter alive. Growth after interpreter closure is rejected.

The embedding renderer reserves its conservative canvas/PNG workspace before
creating the rasterizer or evaluating code. Interactive scene operations grow a
separate reservation before publication. That reservation stays with the scene
between commands and releases on scene discard or session closure. Canvas and
scene reservations therefore compete with the actual R heap and numerical
reservations rather than passing independent limits in isolation.

Raw unserialization reserves its native input snapshot before copying cells.
Compressed input expands through an admitted streaming byte buffer. Replacement
buffers are charged together while both allocations coexist; gzip and bzip2
workspace estimates and a bounded XZ decoder reservation remain alive until
codec teardown. These charges remain with the original session across R
restoration hooks and unwind. Connection streaming remains a separate path.

Production serialization writers use the same admitted buffer. Its reservation
survives the allocation and copy into the final R raw vector, or the external
stream callback, so source values, native output and the destination compete
for the session's one byte limit. Reference tables, connection streams and
saveRDS compressor workspaces also retain their original-session reservations.

Imported executable code may share plain readonly string literals through
8192 nonowning cache slots. The fixed native slot array is admitted before
allocation and never grows; a rejected cache reservation leaves decoding
available without caching. Entries hold checked generation links rather than
GC roots. Ordinary serialized data and literals with metadata keep their
separate decoding paths, and R mutation duplicates shared readonly values.

Regex pattern/subject scalar buffers, native capture tables and repeated-match
buffers reserve their backing before allocation. Returned captures and partial
iterators retain that reservation while their backing remains alive. Replacement
growth admits both old and new allocations until the old backing is released;
rejection preserves the existing values and charge. These guards observe the
original owner's closure and cannot allocate new backing afterward. Engine
compilation/matcher allocations, native replacement strings and several facade
intermediates remain under `rport-cvs2.8`; this is not total regex accounting.

`max_arena_nodes` limits simultaneously live nodes. Reclaimed slots remain
reusable, as in GNU R; a live-node cap is not also charged as a cumulative
allocation quota. Execution time and cancellation independently bound work.
Bootstrap finishes with full collection; bounded requests reclaim old temporary
graphs at an already quiescent host entry when the live baseline exceeds three
quarters of either limit.

These are accounted bytes, not process resident memory. Allocator metadata,
shared font caches, unregistered library scratch, caller-owned drawing targets,
GPU allocations, browser infrastructure and network/AI hosts are outside this
ledger. The canvas reservation is a conservative admission estimate rather than
an allocator-level measurement. Browser linear-memory containment and host
worker cancellation remain separate controls. Bead `rport-cvs2` tracks completion
of the remaining allocation paths; this change does not close that parent.
Permanent symbol/sentinel storage now shares the original heap ledger.
Retained page capacity, allocator metadata and other physical storage overhead
remain under `rport-cvs2.11`; closing an individual workspace gap does not close
the total-memory parent.
