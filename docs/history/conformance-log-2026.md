# Conformance Log (2026 Archive)

This file archives dated historical checkpoint prose, pre-split `r-embed`
regression notes, and integration diaries moved out of
[`../conformance.md`](../conformance.md). It is historical evidence only; do
not run the superseded `r-embed` commands against the current workspace. For
current strict parity status, commands, and policies, see
[`../conformance.md`](../conformance.md),
[`../compatibility-review.md`](../compatibility-review.md), and the generated
[`../capability-evidence.md`](../capability-evidence.md).

## October 25, 2026 historical checkpoint

The earlier 2026-10-25 historical checkpoint passed **1,261/1,261** curated cases
(1,193 normal and 68 expected errors) at source `90588275`, with zero failures,
skips, xfails, timeouts, or unattempted cases. Six release shards use the pinned
GNU oracle and the unchanged 300-second deadlines. The
[checkpoint](../ci-checkpoints/gnu-conformance-complete-2026-10-25.json) and
[all case results](../ci-checkpoints/gnu-conformance-complete-2026-10-25-cases.json)
record the exact source, corpus, locale, oracle, and browser artifact identities.
That receipt certified the curated portable profile at that source revision;
it is historical evidence, not a fresh post-split result. Full upstream tests
and native localized monetary formatting retain separately tracked work.
The current post-split expectation is 497/497 core cases and 1,209 full
behavior comparisons, with six intentional GNU serialization wire-format
incompatibilities excluded from that parity claim. The focused
32-bit strict-Miri default test passes; the full-options Miri stress run was
interrupted after more than 40 minutes and is tracked as incomplete in
`rport-jxfp.3.12.6.16.3`.

## October 5, 2026 upstream checkpoint and earlier slice gate

The inspected October 5 checkpoint at `4a892f00` observed 12/15 curated slices
passing and 12 whole drivers passing, with 26 whole-driver failures, 31 skips and
`utf8.R` unfinished. See [the execution evidence](../capability-evidence.md) for the
complete same-commit counts and GNU-side failure distinction.

An earlier curated upstream slice gate passed 15/15 live stock-R comparison
cases with zero expected failures. This is historical evidence, not a fresh
verification of the current revision. The slices include the `any-all.R` helper path through
`deparse(substitute(.))`, `do.call()`, list concatenation, named `na.rm`, and
`identical()`. The complex slice now covers parsed imaginary literals, complex
vector construction through `c()`, complex powers, `sqrt`, `exp`, `log`,
trigonometric functions, and the `Re`/`Im`/`Mod`/`Arg`/`Conj` primitive family.
The structure slice covers `structure()` attribute attachment, dotted stock-R
attribute remapping for `.Dim`, `.Dimnames`, and `.Label`, `attributes()` named
list results, and factor/class preservation.
The primitive slice includes base namespace-qualified primitive lookup through
`base::`, primitive classification, callable builtin resolution, per-session
`.ArgsEnv`/`.GenericArgsEnv` prototype metadata for `args()`, and the
`tools::langElts` language-element registry used by GNU R's primitive
accounting checks. The empty-vector formatting/IO slice covers zero-length
`format`, `format.info`, `noquote`, `nchar`, `nzchar`, path mapping, and
filesystem predicate/create behavior against live stock R.

## Test-first GNU regressions (September 9, 2026)

This dated section is archival evidence from the pre-split workspace. Its
`r-embed` paths and `cargo test -p r-embed` commands describe crates and test
targets that no longer exist; do not run them against the current workspace.
The behavioral lessons remain useful history, but current proof must come from
the post-split conformance and workspace gates.

The public `RSession` probes in `crates/r-embed/tests/gnu_red_methods.rs`,
`gnu_red_restarts.rs`, and `gnu_red_compiler.rs` were added as deliberately failing
regressions, at the user's request. They use ordinary test assertions, with no
`ignore` or `should_panic` attributes. No production behavior was changed when
these tests were introduced. A subsequent implementation now passes the eight
original failures; broader regression checks remain necessary for each change.

Run all three targets, including failures in later targets:

```bash
scripts/cargo_dev.sh test -p r-embed \
  --test gnu_red_methods --test gnu_red_restarts --test gnu_red_compiler \
  --no-fail-fast
```

At introduction, all nine exact expectations passed against pinned GNU R
`bac583951b728e97b9786804d3b4081f0fe18df5`; the port had eight failures and one
passing control. The failures cover S4 `callNextMethod` (`rport-sewq`), S3
`Recall` (`rport-m4w9`), implicit abort and explicit restart metadata
(`rport-rm1k`), and imported bytecode following retained source instead of
instructions (`rport-uewq`). The implementation work is tracked in Beads; adding
tests alone did not close those issues. Further tests cover repeated continuation
calls, argument overrides, method cleanup, Recall visibility and closure identity,
implicit-abort recovery, guarded math rebinding, factor iteration, and compiled-loop
cancellation and time limits. Restart and S4 metadata are also exercised with
collection forced at every allocation. Malformed loop control flow is rejected
before execution. These are bounded checks, not a claim of complete compiler,
methods, or memory safety parity.

The compiler fixture generator is
`crates/r-embed/tests/fixtures/gnu-red-compiler/generate.R`. Two probes mutate
valid GNU instruction streams without changing their retained source: SQRT to
EXP, and a loop's LT to GT. Both mutated closures were also executed in GNU R,
returning `54.59815` (rounded to six decimal places) and `-1`, respectively.
The unmodified compiled `abs` fixture passes in both runtimes as a control.

### Differential discovery probes

The `gnu_red_computed_calls`, `gnu_red_connection_semantics`, and
`gnu_red_language_contracts` integration targets contain normal assertions against
GNU R, including unresolved differences. They deliberately fail while those
contracts are missing; they are neither ignored nor marked `should_panic`.
Consequently the full workspace suite is currently red.

Run all three without stopping after the first failing target:

```sh
scripts/cargo_dev.sh test -p r-embed \
  --test gnu_red_computed_calls \
  --test gnu_red_connection_semantics \
  --test gnu_red_language_contracts \
  --no-fail-fast -- --test-threads=4
```

The initial discovery run found **8 failing probes and 5 passing controls**:
four compiled namespace-call cases, nested sink routing, automatic opening by
`readLines()` and `writeLines()`, and S3 method `match.call()` differ from GNU.
The four namespace failures exercise one known failure family, not four
independently established root causes. Computed callable arguments, S3 class
order and named arguments, and shared-environment serialization match the tested
GNU cases.

Exact R expressions and reference stdout are recorded in
`crates/r-embed/tests/fixtures/gnu-differential-wave9/oracle.json`, using the
source commit pinned by `oracle/r-oracle.json`. Fixture-backed cases first load
the listed RDS into `f`; other expressions run directly with `Rscript --vanilla`.
Owned behavior gaps are tracked by `rport-tte8`, `rport-g41y`, and `rport-inie`.
This discovery batch changes tests and evidence only, not runtime behavior.

The subsequent repair batch fixes seven of those eight initial failures:
compiled namespace calls now use the evaluator's primitive identity resolution;
line-based I/O temporarily opens closed connections without deleting them; and
sink routing respects capture boundaries, restores the previous sink, and tees
split output. Two additional GNU sink-stack regressions also pass.

The full repair validation reported 3,095 passing tests, one unresolved S3
`match.call()` failure, and five ignored tests. The fresh Wasm contract suite
passed all 22 tests. This is not a green full-workspace or full-parity claim.
`gnu_red_match_call` additionally tests ordinary formal matching and explicit
`definition`/`call` arguments against pinned GNU results; `rport-dat7` owns those
contracts. The S3-specific source-call contract was tracked by `rport-inie`.
At that checkpoint, the separate `gnu_red_match_call` run confirmed both added
probes failed on the port while passing in GNU R. Together with the S3 case,
three ordinary call-metadata tests were red; none was ignored or converted to
an expected panic.


The next repair batch addresses those three call-metadata failures. `structure()`
now copies its input before adding attributes, preserving aliases and literal
expressions shared with a call. `match.call()` uses formal argument matching,
handles explicit definitions and calls, and retains forwarded dots without
forcing argument expressions. Additional tests exercise ambiguity errors,
formals after `...`, unexpanded pairlists, source preservation under GC stress,
and S3 substitution. These are bounded behavioral contracts, not proof of every
S3/S4 dispatch edge.

This batch also installs the GNU base `alist()` closure, preserving expressions,
symbols, missing arguments, and names without evaluating the supplied arguments.
Native regressions cover these contracts, including exact function-body
introspection. The freshly rebuilt Wasm runtime passes all
23 browser contract tests, including the new structure, call-matching, and
`alist()` checks. The broader compiler, serialization, graphics, isolation, and
memory-accounting work remains tracked separately; full GNU parity is not yet
established.


A follow-up oracle probe exposed repeated literal `...` in an explicit
`match.call()` source: the port duplicated forwarded arguments. The correction
substitutes only the first occurrence, strips remaining dots from expanded
calls, and preserves them in an unexpanded pairlist, matching GNU's `subDots`
and `StripUnmatched` behavior (`rport-w2xr`).


The full native checkpoint completed with **3,112 passed, zero failed, and five
ignored tests**, including the formerly red call-metadata cases. This full run
preceded the final repeated-dots and exact `alist()` body corrections; those
follow-ups pass all **22 focused native language tests** and all **23 rebuilt
browser contract tests**, rather than being counted as part of that earlier
full run.


The next bytecode batch adds GNU `DUP` (opcode 5) execution. A pinned-GNU
instruction fixture checks integer/NA results and method dispatch during GC;
mutated streams distinguish execution from retained-source fallback and check
invisibility. The validator rejects an empty stack and growth beyond the
adapter's 64-value stack bound. Seven focused native bytecode tests and the
separate stack-validator test pass; the rebuilt Wasm suite passes 24 contracts.
These checks cover this opcode, not the full GNU instruction set.


A subsequent discovery test was **red**: GNU `SWITCH` (opcode 102) was not
executed by the bounded adapter (`rport-bzxv`). In `gnu_bytecode_switch`, ordinary
named/default results pass, but changing the first branch's compiled constant
still runs the retained source. GNU executes the modified branch. The two-test
run reports **one pass and one failure**; the failing regression is neither
ignored nor marked as an expected panic. Reproduce it with
`scripts/cargo_dev.sh test -p r-embed --test gnu_bytecode_switch`. Consequently,
that discovery checkpoint was not green. Enabling this opcode required
validating target vectors and control-flow stack states, along with
string/numeric selection, defaults, and fallthrough semantics.


The SWITCH repair validates constant-pool types, nonempty offset tables,
instruction boundaries, forward jumps, and stack states at every possible
successor before execution or serialization. The runtime preserves exact
string matching, numeric/default selection, fallthrough, and visibility. Seven
native tests pass, including changed bytecode surviving a serialization round
trip and malformed constant/jump tables failing without losing the session.

Two separate bounded fixes allow explicit `serialize(NULL, NULL)` and validate
complex QR (`zgeqp3_`) signed dimensions/workspace sizes before allocation.
The latter reserves its matrix, norm, and Householder scratch against the
active session's transient budget; this is not total native memory accounting
or a claim of complete complex-QR numerical parity.

Public memory `serialize(..., refhook=...)` now follows GNU's persist-hook
protocol for ordinary environments, weak references, and external pointers.
NULL hook results fall back to ordinary serialization; nonempty character
results write `PERSISTSXP` and restore through the matching unserialize hook.
Special environments are excluded. CHARSXP allocation now records GNU ASCII/UTF-8
gp bits so serialized persistent names match the GNU wire fixture. Eleven native
hook tests and the rebuilt Wasm persistence contract pass. Stream/connection
`R_Serialize`/`R_Unserialize` hooks remain separate.

Real QR now uses the same caller-side checks as complex QR: signed dimensions, checked m*n arithmetic, exact payload length, and reserved a_copy/jpvt/tau plus the queried work array. Three focused native safety tests and the public qr() suite pass. This is still not total native memory accounting.

C persist-hook function pointers now work on the buffered R_Serialize/R_Unserialize path, including NULL hook data, PERSISTSXP emission, missing-restore errors, and restore replacements. Public serialize(..., refhook=...) still passes. Real Cholesky now reserves caller scratch like QR. GNU AND1ST/AND2ND/OR1ST/OR2ND execute with CFG validation, NA/short-circuit/visibility contracts, and mutated-bytecode proof against retained source.

Complex QR now reserves caller-owned scratch (`a_copy`, `rwork`, `jpvt`, `tau`,
and the queried work array) against the active session budget, after checked
dimension/length validation. Three focused native safety tests pass. This is
not total native memory accounting or complete complex-QR numerical parity.
Arbitrary CRAN support remains outside scope; the other broader parity gaps
remain tracked.

## October 5 package integration execution

The local package integration snapshot `9dd351f9` passes the complete 36-case
embedding suite under the normal faer/renderplot profile and the focused real
Chromium namespace cases, including worker reset. See the
[execution receipt](../ci-checkpoints/portable-namespace-9dd351f9.json) and
[acceptance details](../runtime-ownership-acceptance.md#portable-package-integration-checkpoint-2026-10-05).
The last complete showcase run remains the separately identified `3b6bac17`
report: 46 pass, 13 fail, zero skipped/flaky. Later focused corrections do not
rewrite that complete result. No new full conformance or whole-upstream total
is claimed, and the graphics-enabled upstream execution profile remains open.

## Complete package and showcase integration checkpoint

The runtime source snapshot `6823f00e` passes all 39 native embedding tests,
all eight portable methods controls, and all 60 Chromium tests: the original
59 plus a worker reset/reimport regression. There are zero skipped or flaky
browser tests. These runs exercise the real public constructors and retain the
portable facade's explicit empty library search policy. Namespace identity,
lazy class metadata, ownership/error recovery, compiled inherited/ANY methods,
and the existing real package corpus remain covered.

The unchanged sunflower gallery and editor/download flows pass twice each on
the actual release output from `a2d9e494`. Binaryen 133 optimizes that output
with `-Oz` while preserving its input features; the production package is
22,822,273 bytes against the unchanged 26,214,400-byte budget. Node execution
and the complete browser run use the same verified Wasm bytes. The session's
15-second evaluation limit and the example itself are unchanged. See the
[commit-bound execution receipt](../ci-checkpoints/package-showcase-6823f00e.json)
for source snapshots, artifact hashes, logs, profiles, and individual outcomes.

The complete exact-oracle CI union at `a766d53b` reports 1,048 pass and 133 fail;
all 1,181 cases are accounted for with zero timeouts. This is separate evidence
from the later browser/native snapshot. Its three fewer failures compared with
the reviewed `4a892f00` checkpoint do not verify later unexecuted cases.
The receipt preserves every failing inventory entry rather than declaring them
implemented from name matching.

Whole-driver diagnostics now use explicit graphics/device/package/faer
profiles and preserve completed and timed-out outcomes. `demos.R` and
`reg-plot-latin1.R` complete both engines but retain strict output differences.
`reg-S4.R` and `utf8.R` reach classified 180-second Rust diagnostic timeouts;
these shorter diagnostics do not substitute for the intended 1800-second CI
profile. Native S4 first-use dispatch and Latin-1 normalization setup are
repaired, but those whole programs are not recorded as passing.

The subsequently downloaded complete `a766d53b` upstream CI union accounts
for all 85 workloads: whole drivers 12 pass, 27 fail, 31 skip; curated slices
12 pass, 3 fail. Under the intended 1800-second profile, `utf8.R` completes
(Rust 1335.122 seconds) with a strict output difference. GNU Latin-1 setup
succeeds on Linux; that driver also has a strict output difference. These
completed CI results supersede the earlier incomplete whole-driver join,
while the shorter local diagnostics retain their own classifications. The
receipt includes every case, engine phase, profile and the raw union hash.

The output-contract correction at `826b0d46` comes from independently running
the pinned GNU executable: `capture.output(x)` does not see a caller-local
print method, while `capture.output(print(x))` does. All five output tests pass,
including exact local/default/qualified/global print visibility under native
and portable constructors. No runtime lookup was changed to satisfy the old
incorrect expectation. Full workspace and broad GNU compatibility remain
separate gates.
