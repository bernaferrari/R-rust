# Safe API audit

The interpreter stores R objects in a session-owned heap. The evaluator,
collector and package loaders use generation-checked handles. Native math,
resource accounting and CLI signal handling still call platform APIs.

## Written Rust safety inventory

The same parser counted the original runtime and CLI source directories at
`094136f0` and every workspace crate's `src` directory at `d426469aa`.
The broader current scan found 23 sites, a reduction of 23,285. The production
scan excludes explicit test-only modules and items. Neither scan expands
macros or audits dependencies, generated bindings or external libraries.

| Source scope | Blocks | Unsafe functions | Unsafe function types | Unsafe impls | Foreign modules | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original including tests | 14,649 | 8,413 | 213 | 5 | 28 | 23,308 |
| Original production | 9,614 | 8,187 | 200 | 5 | 28 | 18,034 |
| Current including tests | 21 | 0 | 0 | 0 | 2 | 23 |
| Current production | 21 | 0 | 0 | 0 | 2 | 23 |

Reproduce the counts with `ast-grep` installed. The two reports for each
revision include per-file counts. The baseline uses the three source trees
from its original audit.

```sh
baseline=$(mktemp -d)
git archive 094136f0 crates/rmath/src crates/nmath/src crates/r-host-cli/src |
    tar -xf - -C "$baseline"
python3 scripts/unsafe_syntax_report.py --source-root "$baseline"
python3 scripts/unsafe_syntax_report.py --source-root "$baseline" --production
python3 scripts/unsafe_syntax_report.py
python3 scripts/unsafe_syntax_report.py --production
bash scripts/audit_safe_api.sh
```

## Remaining platform boundaries

| Source | Sites | Purpose |
| --- | ---: | --- |
| [r-math sysmath](../crates/r-math/src/sysmath.rs) | 14 | A foreign module and 13 calls to host math functions. The crate denies unsafe code by default and makes an exception for this module. |
| [r-system-math](../crates/r-system-math/src/lib.rs) | 7 | A foreign module, four math calls and initialization and collection of resource usage. |
| [r-host-cli](../crates/r-host-cli/src/main.rs) | 2 | Install the interrupt handler and write the prompt from the handler. |

## Session ownership

The `r-core`, `r-base`, `r-stats`, `r-graphics` and `r-runtime` crate roots
forbid unsafe code. A session owns its heap and symbol interner. The heap
owns the random stream, math state and evaluation context. Interpreter
operations borrow that state explicitly. No thread-local current interpreter
or raw instance callback is needed.

A `ValueId` identifies a slot and its generation. Reusing a slot increments
the generation so stale handles fail lookup. Collection traces roots held
by the heap, stack, root table and evaluation boundary. Weak references and
pending finalizers have separate lifetime rules. The `value_heap` and
`for_loop_gc` integration tests exercise slot reuse and collection during
evaluation.

The embedding facade returns owned snapshots. Keep raw interpreter handles
out of the UniFFI and Wasm interfaces. The app-facing audit checks for
specific public C types and unsafe syntax. Run it alongside the workspace
inventory and the Android global declaration audit.
