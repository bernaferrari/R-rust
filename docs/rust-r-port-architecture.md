# Rust R Port Architecture

This document describes the current pure-Rust runtime. For the design
rationale and the migration that produced it, see
[`pure-rust-foundation-plan.md`](pure-rust-foundation-plan.md). The
conformance oracle is a pinned GNU R; preserving R language semantics
against it is the project's first constraint.

## Workspace DAG

The runtime is a one-way crate DAG, verified cycle-free:

```
r-math  <  r-core  <  r-stats  ┐
                  <  r-graphics ┴<  r-base  <  r-runtime  <  adapters
```

| Crate | Contents |
| --- | --- |
| `r-math` | Statistical functions exactly as netlib/GNU organize them: distributions, special functions, samplers. Explicit `&mut MathState` and RNG closures — no ambient state. |
| `r-core` | The object model and machine: `ValueId`, `Heap`, `RObject`, interner, GC/roots, parser, evaluator, environments, the primitive-authoring API (`prim`), the primitive-id vocabulary, attribute machinery, print/regex/civil/rbg1 support. |
| `r-stats` | Statistical builtins: dpq surface, samplers, sampling algorithms, summaries, RNGkind/set.seed, loess/predict, ARIMA, FFT, spline and smoothing kernels. |
| `r-graphics` | Graphics builtins: plots, axes, colors, devices, the `par()` surface. |
| `r-base` | The primitive registry (central dispatch), datasets and baked assets, session bootstrap, R-level namespace population (`assets/rlevel/` package manifests and R sources). |
| `r-runtime` | Host integration: session facade (`PureSession`), owned-value snapshots, and the `embed` boundary module adapters consume. |
| adapters | `r-host-cli`, `r-wasm`, `r-uniffi` — thin platform shells over `r-runtime::embed`. |

Supporting infrastructure: `r-graphics-engine` (low-level scene/render
types), `r-device-android-headless`, `r-device-vello-gpu` (device backends).

The interpreter crates (`r-core`, `r-base`, `r-stats`, `r-graphics`, `r-runtime`)
forbid unsafe code (`r-math` denies it except in `src/sysmath.rs`). For numerical
parity and Unix process-resource accounting, `r-base` and `r-stats` use the
isolated `r-system-math` adapter for host libm's `log`, `exp`, `tanh`, and
`atanh` plus `getrusage`-backed CPU time. On Wasm and Windows the numerical
entry points use Rust's floating-point methods and process CPU time is reported
as unavailable.

## Serialization

Public R serialization uses `r_core::gnuser`. It reads and writes GNU
version 2 and 3 streams for supported values, including ASCII, XDR and
native binary. The default for `serialize(x, NULL)` is version 3 XDR.
The internal RBG1 graph codec serves bundled runtime assets. Persistent
reference hooks (`PERSISTSXP`) are supported through `PersistentNamer`,
`PersistentRestore` (`Lookup`, `Package`, `Hook`, `LazyFetch`), and
`call_reference_hook`, wired into `serialize`, `unserialize`, `saveRDS`,
`readRDS` (`r_base::primitives::serialization`), and lazy-load database
restoration (`r_base::lazyload`).

## Object model

- **`ValueId`** stores a slot index and generation in eight bytes.
  The session's `Arena` uses them to look up a live slot in constant time.
- **`RObject`** is the typed payload enum: vectors own Rust `Vec`s,
  pairlists and language nodes are struct variants, environments and
  closures are data. GC traces these edges directly.
- **Copy-on-write** discipline: mutation rebuilds object/attribute
  chains rather than mutating aliased objects (`copy_with_attrib` in
  `r-core::attrib` is the canonical shape).
- **GC** is generational mark-and-sweep over explicit root tables owned
  by the heap — no manual protection ledger, no thread-local stacks.

## Ownership and control flow

- Each `Session` owns one `SymbolInterner` and one `Runtime`. The runtime
  groups the arena, evaluator, conditions, I/O, packages, resource limits,
  graphics, RNG and math state. Existing APIs refer to `Runtime` as `Heap`.
  Evaluation borrows the runtime and interner separately.
- Errors are **`Result<ValueId, RSignal>`** end to end — conditions,
  jumps, and returns are data in `RSignal`. There is no panic channel,
  so `panic = "abort"` targets (wasm, Android) are sound.

## Closure and loop compilation

The native and Wasm evaluators share a portable instruction set in
`r-core/src/eval/jit.rs` (with submodules under `r-core/src/eval/jit/`).
New sessions default to JIT level 3 (overridable via `R_ENABLE_JIT`).
`compiler::enableJIT()` takes a level and returns the previous setting.

| Level | When new code compiles |
| --- | --- |
| 0 | On an explicit `compiler::cmpfun(f)` call only |
| 1 | Large closure bodies on first use |
| 2 | Also small closures on repeated use |
| 3 | Also loop bodies, before iteration |

Compiled closures retain their formals, source body and environment. The
compiler specializes finite scalar double arithmetic and predecodes blocks.
It checks the operator binding at execution time and uses ordinary R dispatch
for masked operators, classed values and vectors. Other calls keep their
original argument expressions for promise forcing and method dispatch.
Each session owns its instruction cache. Imported GNU bytecode v12 is lowered
through `r-core/src/eval/jit/imported/` and dispatched via `eval_bytecode`,
with the original `BCODESXP` retained for `bodyCode()`, disassembly, and
serialization. See [compatibility-review.md](compatibility-review.md) for
current bytecode coverage.

### Ownership during integer replacement loops

For a single plain integer replacement such as `for (i in indices) x[i] <- i`,
the compiled loop copies the target once into a private Rust vector. Only that
unpublished vector can be edited. The original heap slot stays unchanged even
when another binding, closure, retained handle or the sequence itself points to
it. The index and replacement can each be the counter or a fixed integer scalar.
The evaluator checks the local destination, temporary binding, operators and
base dispatcher before entering this callback-free path. Class dispatch,
active bindings and arbitrary expressions use normal evaluation.

The scan checks cancellation and deadlines every iteration. It publishes the
completed prefix and its last counter together before any collection or resumed
evaluation. An exceptional index resumes ordinary subassignment at that index
so growth, negative and missing indices retain their usual behavior.

## The primitive registry and domain split

`r_core::primitive_ids::PrimitiveId` identifies each primitive. Its explicit
discriminants preserve the existing numeric IDs. GNU serialization uses the R
name. The evaluator stores the enum in `RObject::Primitive` and passes it to
`r-base` for dispatch.

`crates/r-base/src/primitives.rs` dispatches to implementations organized by
domain under `primitives/`. Statistical and graphics kernels live in
`r-stats` and `r-graphics`. They share argument evaluation and coercion through
`r_core::prim`.

Much of GNU's base/utils/stats surface is R-level code, not C builtins:
the bootstrap evaluates pinned per-package R sources
(`assets/rlevel/` manifests such as `base/manifest.txt`, `utils/manifest.txt`,
`stats/manifest.txt`, `methods/manifest.txt`, and `grDevices/manifest.txt`,
alongside `compiler.R`, `tools.R`, and `utils.R`) into their namespace
environments, so closures capture the namespace exactly as GNU's lazy-load
installs them.

## Validation gates

- **Strict conformance & upstream parity** (`1,309/1,309` curated
  conformance cases, `15/15` curated upstream slices, `10/10` whole-script diff
  checks, and `51/70` enabled whole upstream drivers — `35 pass` byte-exact,
  `16 xfail` exiting `0`, `19 skip` per `tests/upstream-r/dispositions.tsv`
  against pinned GNU R 4.7.0 r90451). See [conformance.md](conformance.md) and
  [compatibility-review.md](compatibility-review.md) for details.
- **`rmath-test`**: standalone math/RNG golden tests including bit-exact
  golden RNG streams for both walker sampling algorithms.
- **`r-math`**: distribution and special-function oracle suite.
- **Adapters (`r-uniffi`, `r-wasm`)**: smoke/contract suites verifying owned
  values, errors, numeric contracts, graphics, and session isolation under
  `panic = "abort"`.
- Fixture and test accounting is maintained by the workspace harness and
  [`capability-evidence.md`](capability-evidence.md); use the generated
  reports rather than hard-coded per-crate totals.

## Lint policy

Clippy correctness lints are enabled workspace-wide; the unsafe-op
allowlist is retired because the operations it tracked no longer exist.
The workspace is clippy-green under `-D warnings`; remaining scoped allows are
local implementation exceptions rather than a crate-wide lint tail.
