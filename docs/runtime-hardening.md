# Runtime hardening assessment

**Archival hardening log.** Most entries describe the retired SEXP arena,
`rmath`, and `r-embed` architecture. They are preserved as historical evidence;
paths, fixture locations, test counts, and control-flow statements are not
current post-split instructions or status unless independently restated in the
current architecture documents.

This change improves memory ownership, R behavior and deployable browser/mobile
boundaries. It does not establish complete GNU R compatibility or a proof that
all internal unsafe code is sound.

## Garbage collection and ownership

Rust roots have stable slot/generation identities. Guards retain their owner
lifetime and cannot move between threads. Reprotection rejects stale identities
and values belonging to another session. Managed roots and the legacy
PROTECT/UNPROTECT stack have distinct removal rules; scope cleanup cannot revoke
an independently held managed guard. Context pointers are derived through
UnsafeCell after the owning allocation enters the context stack.

The collector marks through an explicit worklist, visiting objects before their
children. Deep and cyclic graphs no longer consume one native stack frame per
edge. The native regression covers 30,000 nodes; its Miri variant covers 256.
Raw interpreter modules are now crate-private. Embedders use owned values and
session handles; downstream raw-module compile-fail tests check this boundary.
See [the safety audit](safe-api-audit.md) for limits of this containment.

Arena access now rejects a second mutable lend of the same session before
creating the reference. The guard unwinds cleanly and allows deferred collection
after the borrow ends. Session parsing no longer obtains `&mut RInstance` through
a shared `&self`. Vector header access checks the active union tag, exposing and
correcting invalid reads in indexing, comparisons and symbol formatting.
Graphics parameter queries snapshot owned values before allocating R results.
Evaluator input expressions, evaluated builtin arguments and on-demand internal
primitives are rooted across re-entry. Bytecode variable lookup now roots live
operands before forcing promises or invoking active bindings; zeallot and small
forced-collection regressions exercise the reclaimed-vector counterexample.
String/list element reads and writes now check tags, buffers and indices before
pointer arithmetic. String writes also record old-to-young GC edges, verified
by a previously failing remembered-set regression. A Miri reproducer that wrote
past a string buffer now reports a checked error instead.
These changes reduce concrete aliasing hazards; they do not remove all raw core
internals or establish whole-interpreter soundness.

Pending signalled conditions and math-library warning calls now belong to each
session's error state. The collector marks and updates these roots, including
nested warning-call stacks. Scoped warning cleanup restores its creating
session, even when another session is ambient. Two targeted tests force GC and
switch sessions on the same thread. Calling-handler markers, tryCatch
handler-class stacks and source-reference state are now session-owned as well.

## Environment and process access

Each interpreter owns its environment overrides. `Sys.setenv` writes to this
map and `Sys.unsetenv` records an explicit absence. Neither operation changes
the host environment. This also applies to trusted native sessions. Timezone
selection reads `TZ` through the same map. Once the parser sees a true
`_R_USE_PIPEBIND_` value on a pipe binding attempt, that interpreter keeps the
syntax enabled until it is dropped.

A missing key can fall back to the live host environment only after a native
host grants process access. Browser files and a path policy each disable this
fallback, even after a grant. Android and Wasm always deny process access.
An explicit unset masks any host value. Native startup separately reads the
locale categories, package source retention and JIT configuration. These are
initial settings, not a snapshot of every host variable.

Native `setwd` and `source(chdir = TRUE)` require process access and can
affect other interpreters sharing the host working directory. Use a separate
process when that sharing is unacceptable. Browser sessions maintain a
virtual working directory.

## Faithfulness

The public solve implementation uses the selected numerical backend, with
column-major layout, real/complex coercion, result shape and tolerance handling.
The faer LAPACK adapters use packed-LU condition estimation and corrected pivoted
Cholesky rank/permutation handling. Complex products retain matrix names and use
plain transposes for crossprod, matching R.

Wrappers use normal R evaluation and promise behavior. Plot requests execute R
code and S3 dispatch, including user methods. Atomic as.list copies payloads;
closure conversion exposes the original expression instead of bytecode. Call
coercion counts linked cells instead of reading a pointer through the vector
length union, eliminating the intermittent enormous allocation seen in zeallot.

LOESS now has an owned Rust fitting and prediction engine, with faer SVD,
robust iterations, interpolation and standard errors. Portable graphics supports
shared coordinates and layered fitted curves, with GEPretty linear axis ticks.
Numerical operations reject oversized workspace estimates before allocation and
poll cancellation during local fits, interpolation and exact diagnostics. See [contracts and limits](loess-and-portable-graphics.md); legacy native helper ABIs remain unsupported.

## Platform behavior

The browser defaults to Rust in a Worker. It handles ordinary R errors without
losing the session, but cancellation resets the Worker and its in-memory state.
Unexpected interpreter panics close the session before reuse. Browser builds use
a pinned nightly with Wasm exception handling because R control flow relies on
unwinding. The production size gate measures the delivered runtime assets.

UniFFI is restored to the workspace, so its worker, cancellation, callback and
ownership tests participate in the standard suite again. Kotlin binding
regeneration is checked. UniFFI now publishes retained results before queuing
terminal callbacks; callbacks can immediately retrieve completed eval/plot
results. This is host-side validation; it does not replace Android or iOS device
testing. Package tests unpack committed fixtures into
independent temporary directories, avoiding partial developer-library caches.

## Validation recorded during hardening

- Workspace: 2,674 passing tests after accessor, LOESS resource/NA, axis and callback
  integration.
- Strict pinned-GNU-R three-way parity: 634/634, zero expected failures/skips.
- LOESS numerical oracle tests: 23/23 with faer and 23/23 with the system-backend
  profile, including multivariate, weighted, robust and uncertainty contracts.
  Five additional execution/NA regressions pass on both backends.
- Public LOESS: eleven tests, including model frames, matrix predictors, malformed
  models, omission metadata, cancellation/recovery and serialization under forced
  collection.
- Linked system LAPACK adapter contracts: 32/32 on macOS Accelerate.
- Targeted Miri this pass: the out-of-bounds string setter regression and shared
  invalid-index/tag access tests passed. The setter test first reproduced a
  write beyond its allocation; native tests also reproduce and fix a missing
  string write barrier.
- Earlier targeted Miri: nested arena lend rejection, bytecode lookup during collection,
  and character-header initialization passed in the preceding pass. The header test first
  reproduced an uninitialized true-length read, then passed after all four
  constructors initialized the full shared header. Earlier serialization under
  GC torture, nested on.exit/GC contexts and deep cyclic traversal also passed.
  Leak checking was disabled; these
  runs do not establish strict-provenance or whole-interpreter soundness.
- Actual Wasm execution: Node contracts and Chromium production UI/Worker
  evaluation, errors, nonlocal control flow, PNG and cancellation/reset passed.
- Production assets: Kotlin UI 374,563 bytes; Rust runtime 9,901,261 bytes, including bundled Noto Sans.
- Kotlin UniFFI generation matches the checked-in bindings.

Reproduce with cargo test --workspace, scripts/conformance_parity.sh --check
--strict (using the pinned oracle), scripts/wasm_m3_smoke.sh and the production
browser procedure in [web architecture](web-architecture.md). CI also checks
formatting, warnings-denied Clippy, the capability inventory and API boundary.

## What prevents a whole-port 9/10 claim

The [generated compatibility inventory](capability-evidence.md) records 634
curated fixtures and selected probes for seven packages. Of 70 tracked upstream
whole files, only one is marked passing; nine are expected failures and 60 are
skipped. These are coverage limitations, not percentages of the language.

The next acceptance bar is substantially broader upstream whole-file and real
package execution, an audit of remaining raw union access and ambient session
aliasing, complete graphics contracts, larger statistical workloads, and
measured device/performance evidence. The issue tracker retains these follow-ups. Additional translated code or a higher subjective score would
not substitute for those checks.

## September 8 follow-up contracts

Interactive embedding now retains an owned scene between commands: a `plot()`
followed by `lines()` produces the same image as one combined evaluation. A
resize scales the retained scene, and closing the session releases it. Retained
operation accounting has a 16 MiB budget, checked before cloning paths, text or
rasters; exceeding it returns a recoverable error. This budget does not include
all renderer/transient allocations. Partial console/plot output on errors and
complete device lifecycle semantics remain unfinished.

The memory deserializer rejects vector lengths whose minimum encoded payload
cannot fit in the input before allocating R vectors. ASCII string decoding
checks the available bytes before reserving its buffer. Recursive object decoding
is bounded to 128 levels to protect the native stack; legitimate deeper input is
also rejected by this reader. These checks do not establish full serialization
or bytecode wire compatibility.

Named S4 method signatures are reordered to match generic arguments, with invalid
and duplicate names rejected. Generic method tables now have separate environments that preserve lexical
captures; registering one generic cannot overwrite another generic’s methods.
Broader method inheritance and whole upstream methods-suite compatibility remain
unproven.

The same-font GNU R typography corpus now covers 14 expressions at 6, 12 and 24
points. It caught incorrect accent glyphs, spacing and loss of signed glyph depth;
those discrepancies are corrected. These 42 metric comparisons do not establish
pixel parity across arbitrary fonts and devices.

Validation for this follow-up: 2,803 workspace tests passed (five ignored),
followed by all 25 portable-grid tests after the final graphical-parameter merge
fix. Six real-Wasm browser tests passed, including the existing 29 FFT/RNG oracle
cases, persistent layers, S4 signature ordering, independent generic tables and
nonmutating nested grob edits. The safe API audit, formatting, website lint and
production build also passed. These results do not change the whole-upstream
coverage ledger into a full compatibility claim.

## September 8 safety checkpoint

Immutable singleton slots now retain pointers in `OnceLock<AtomicPtr<_>>`
instead of converting their addresses to integers and back. This preserves
pointer provenance without asserting that mutable interpreter objects are
`Send` or `Sync`. The singleton-only regression passes Miri with strict
provenance; this is a narrow result, not a strict-provenance proof for the
interpreter as a whole.

PNG encoding now unpremultiplies its rendered pixmap in place and borrows the
bytes for encoding. It avoids the previous duplicate RGBA canvas (up to 64 MiB
at the 16,777,216-pixel limit). Rasterization, geometry, compression and other
native workspaces still prevent this from being a total process-memory cap.

Conformance helpers default to `target/conformance` and honor explicit Cargo
target directories, so ordinary workspace artifacts cannot silently substitute
for an isolated build. Concurrent conformance runs using different build flags
must still use separate target directories.

Full GNU R remains an open compatibility target. The current whole-file
upstream ledger lists one passing driver, nine expected failures and sixty
skips. Curated cases and narrow oracle comparisons establish useful contracts;
they do not establish full language, package, graphics or I/O compatibility.
Compiler/bytecode and lazy-load formats, broader methods behavior, advanced grid
and device semantics, font/device typography, host-state isolation and total
resource accounting remain substantial work alongside package support.

## GNU bytecode import and dispatch

The target is GNU R r90451, commit `bac583951b728e97b9786804d3b4081f0fe18df5`.
The bytecode version is independent of the version 2 or 3 serialization
container. In that revision's `src/include/Defn.h`, a `BCODESXP` uses
`CAR` for instructions, `CDR` for the constant pool and `TAG` for the
expression cache. GNU's `src/main/serialize.c` writes the following fields
through `WriteBC` and `WriteBC1`.

1. The outer record has a count for the shared language-cell reference table.
2. Each code block starts with a serialized integer vector. Word zero is
   the bytecode version. Each subsequent instruction is an opcode followed
   by its fixed number of operand words. Branch destinations count from
   word zero. GNU serializes decoded words even on threaded builds.
3. A count precedes the tagged pool entries. Nested code blocks share the
   outer reference table. Language and pairlist entries can define or reuse
   cells with `BCREPDEF` and `BCREPREF`. Ordinary entries carry a serialized
   R value. `ReadBC1` initializes the expression cache to NULL.

The pure runtime stores decoded words as little-endian i32 bytes. It traces
constant IDs through the bytecode object. A live compiled closure retains
that object in the heap's compiled-body table and exposes constant zero as
its source expression. The separate baked RBG1 format requires the GNU
dialect marker before it can use the same opcode widths.

GNU `R_bcEncode` accepts versions 9 through 12 and normalizes them to 12.
Public unserialization can recover an incompatible closure's source.
Unknown instructions and incomplete operand sequences in supported code
fail during decoding. Installed-package reads and `lazyLoadDBfetch` check
each block before forcing a promise, including nested code. Their errors
identify the record's file, offset and length. They reject incompatible
versions, absent source pools, out-of-range pool operands and direct jumps
into data or beyond the stream.

Framing alone never enables a new operation. The imported-code adapter in
`crates/r-core/src/eval/jit/imported.rs` recognizes specific load, call,
switch and replacement plans. It checks their required operand types and
control flow before execution. Other well-framed closures can evaluate the
retained expression. Consequently an independently edited opcode stream
can diverge from GNU outside those plans.

Set `R_CHECK_CONSTANTS` before creating a native session to enable GNU's
diagnostics for imported constants. The default of zero keeps no snapshots.
Negative values duplicate loaded literal graphs. Positive levels register
pools after the reader links their cells. The registry retains charged Rust
snapshots keyed by generational IDs. It does not root bytecode. Before a
dead code object is swept, the collector compares its graph and releases
its record. It also checks live pools from level 2 upward. All collections
here are full, so levels 2 and 3 have the same effect. Other checks run
every thousand registrations, at top-level errors and at session shutdown.
Level 4 adds a check after registered `.Call` dispatch and level 5 provides
extra context on that diagnostic.

This runtime compares ordered edges by handle and numbers by bit pattern.
Reference objects retain identity. Replacing an edge with a distinct but
equal object can therefore be diagnosed. A failed check disables the
registry in that session and reports a recoverable diagnostic. The host
stays alive and diagnostics omit potentially large or private values.

To verify the ABI, use Python 3 and a GNU R Git clone containing the commit
pinned by `oracle/r-oracle.json`. The check reads that revision directly
without changing the checkout. It compares all 129 entries against the
enum and `OP` definitions in `eval.c` and both tables in `cmp.R`.

```sh
python3 scripts/check_bytecode_abi.py --r-source /path/to/r-source
scripts/cargo_dev.sh test -p r-core --lib gnuser::bytecode
scripts/cargo_dev.sh test -p r-base --lib bytecode_version_validation
scripts/cargo_dev.sh test -p r-runtime --test imported_bytecode --test gnu_lazyload --test gnu_lazyload_writer
```

Environment serialization now preserves binding frames, shared/cyclic references,
parents and environment locks; imported GNU hash buckets are restored as bindings.
Read-reference entries stay rooted until decoding finishes, including compiled
constants that are discarded after source extraction. This does not implement
active-binding or per-binding lock serialization contracts.

S4 table dispatch now supports unambiguous exact/ANY combinations, omitted
trailing signature arguments, and distinct NULL/missing dispatch. Oversized
signatures fail before registration. Ambiguous wildcard combinations still fail
explicitly; complete class-distance selection and its diagnostics remain open.

Interactive errors now carry partial console output and an optional plot through
r-embed, Wasm and the browser console. Retained-scene budget errors take priority
and do not return a truncated plot as a successful drawing. Wasm callers should
inspect `WasmInteractiveOutput.has_error()` as well as output and PNG; evaluation
errors with partial output now return this result instead of throwing away the
output in a JavaScript exception.

Validation for this batch: `cargo test --workspace` passed 2,823 tests with five
ignored tests; the console and Wasm contract browser suites passed all 13 tests.
Website lint, production/prerender build and the Wasm rebuild passed. These are
regression results, not evidence of complete GNU R compatibility or a security
certification.

The additional malformed-bytecode Miri run was stopped during runtime
initialization without a test result. It reported an exposed-provenance warning
in protection-guard owner reconstruction (`sexp/protect.rs:474`), tracked as
`rport-q1in`; this run is not counted as a Miri pass.


## September 8: drawing visibility and bounded compiler support

Drawing defaults preserve invisible results through S3 dispatch, so an
interactive plot no longer emits spurious `NULL` lines. Custom S3 plotting
methods retain their own visibility, and explicit `print(NULL)` still prints.
Browser plot/log tabs inspect one captured execution rather than rerunning code
without a graphics device. The 70-path Monte Carlo example is covered by an
actual Wasm regression.

For ordinary variable references and self-evaluating atomic constants,
`compiler::compile` and `compiler::cmpfun` produce GNU version 12 code
with an expression index. Standalone `eval` resolves variables in its
evaluation environment. Package serialization can compile these bodies
without replacing the source closure. Other expressions retain the
source fallback and may use private execution plans. General GNU code
generation, optimization passes and source-reference tables are incomplete.

Compiler options and JIT settings belong to the session. The option setter
checks the proposed optimization level against the active JIT level before
publishing changes. Storing an option does not imply that the portable
compiler implements all GNU optimizations.

The shared deparse string buffer now reserves against vector length rather than
subtracting capacity incorrectly. A growing-buffer regression passes strict-
provenance Miri without disabling leak checks. Protection guards preserve the
owning session pointer's provenance; their focused owner-switch Miri regression
also passes (with runtime leak checking disabled). Neither check establishes
whole-runtime memory safety or total allocation accounting.

Matrix Pearson correlation now preserves dimensions and column names, validates
shape and result allocation sizes, and matches a pinned GNU matrix fixture.
Unsupported matrix missing-value policies and correlation methods fail
explicitly. Full correlation semantics remain broader than these cases.


## Browser session files

The console can import and download explicitly selected files. Imports do not
execute R code: `source("script.R")` is a separate command. Each Wasm session
starts in virtual-file mode, including before its first import. CSV/table reads,
`scan`, `readLines`, `readChar`, `source`, `parse(file=)`, and text/CSV writes use
session files. File connections support read, overwrite and append; update modes
such as `r+` and seeking are not implemented. This is a bounded file store, not
full desktop filesystem compatibility.

The store permits 128 user files and 8 MiB of file contents per session.
Each host upload is limited to 1 MiB.
Bundled R resources do not consume this quota. Replacing or moving one makes it a user file.
Paths are relative and reject traversal components. Capacity failures preserve
the existing stored contents. These limits cover stored file bytes only: they do
not include connection buffers, temporary copies, interpreter allocations or all
host allocations, and therefore do not establish a total-memory guarantee.
A fresh session has no imported files. Native embedding keeps its existing host
file behavior unless the embedder enables virtual files or imports a file.

## September 9: additional verified contracts

Vector Spearman correlation now uses average ranks for ties and respects the
supported missing-observation policies. Infinite values rank normally, signed
zeros tie, and constant vectors signal GNU R's zero-variance warning. Pearson
retains its existing calculation path. Matrix rank correlation, Kendall and the
full statistical surface still require more work.

Primitive grid geometry can be edited without changing the original grob,
including nested path edits. Numeric constructor coordinates become units;
coordinate lengths, non-unit edits, polygon ID conflicts and invalid text
rotation are checked. Portable unit lengths count coordinates instead of internal
list fields. Mixed-unit vectors now resolve deferred arithmetic per coordinate,
including recycling, nested addition, multiplication and scalar summaries.
Custom `editDetails` methods now dispatch through the grob class chain,
including caller-local methods and nested paths. GNU comparisons cover field
updates before dispatch, unknown-slot warnings, original preservation and
custom return/error propagation. Display-list editing remains incomplete.

The sequence recycling warning fires once per session. Named timezone
conversions use the bundled tables generated from GNU R zoneinfo, including
New York winter and summer offsets. They leave the host timezone unchanged.

`compiler::enableJIT` now controls the invocation compiler and maintains a
session-local level. Level zero leaves new functions uncompiled; supported bodies
can compile when invoked at an enabled level. Unsupported bodies retain their
source. This is the existing private compiler, not complete GNU compiler API or
bytecode compatibility. Private bytecode serialization still rejects unsupported
wire representations explicitly.

Interpreted symbol lookup now uses the shared environment implementation so
active bindings execute instead of returning their stored function. Both private
bytecode and interpreted execution have explicit collection regressions.
`do.call` now honors its environment and quote controls, evaluates callable
expressions, and roots its constructed argument list. Portable helper function
values retain a session-local dispatch identity without adding user-visible R
attributes. These changes do not establish all evaluator or serialization
semantics.

The native perspective helper rejects facet counts exceeding its signed-index
range before allocating work arrays. That overflow check is one bounded repair;
it does not account for every native allocation or complete perspective drawing.
