# Conformance Dashboard

`scripts/conformance_parity.sh` compares the Rust runtime against stock C R.
It is the release-facing proof that a checked-in fixture behaves the same in
both engines.

On 2026-12-18 (HEAD `9fcb6b6c6`), the full strict conformance run
against the pinned GNU R 4.7.0 r90451 oracle (`RPORT_REQUIRE_PINNED_ORACLE=1`)
passed **1,309/1,309 (100%)** curated cases with zero failures, xfails, or
skips, alongside **15/15** curated upstream GNU R slices, **10/10** whole-script
diff checks, **47/70** enabled whole upstream GNU R drivers (**43**
byte-exact under `--strict`, **47/47** exiting `0`, plus **5** additional
skipped drivers exiting `0`), **99.5%** exported-symbol coverage across the
default 7 packages (**99.0%** `base`, **100%** `stats`, `graphics`, `grDevices`,
`utils`, `datasets`, `methods`), and **99.6%** across all 13 standard packages
(**12/13 packages at 100%**, including `grid` 249/249 and `parallel` 38/38),
with release `r-wasm` compiling cleanly for `wasm32-unknown-unknown`. See
[docs/compatibility-review.md](compatibility-review.md) for the full
per-package export census and upstream driver breakdown.

The earlier 2026-10-25 historical checkpoint passed **1,261/1,261** curated cases
(1,193 normal and 68 expected errors) at source `90588275`, with zero failures,
skips, xfails, timeouts, or unattempted cases. Six release shards use the pinned
GNU oracle and the unchanged 300-second deadlines. The
[checkpoint](ci-checkpoints/gnu-conformance-complete-2026-10-25.json) and
[all case results](ci-checkpoints/gnu-conformance-complete-2026-10-25-cases.json)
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

The harness:

- runs normal fixtures from `tests/conformance/cases/*.R`
- runs expected-error fixtures from `tests/conformance/error_cases/*.R`
- executes stock C R with `Rscript --vanilla`
- executes the Rust interpreter through `tests/conformance/src/main.rs`
- normalizes deterministic output and error text
- compares both engines against checked-in goldens
- treats `tests/conformance/xfail.tsv` as the owned known-gap list
- optionally writes machine-readable JSON and human-readable Markdown reports

The canonical portable profile uses `LC_CTYPE=en_US.UTF-8` and C numeric,
monetary, collation, time, and message categories. This tests UTF-8 text while
matching browser/Android formatting. The harness clears inherited `LC_ALL` and
rejects an unavailable character locale before running cases. For a separate
legacy character-locale check, set `RPORT_CONFORMANCE_CTYPE=C`.

Native sessions also support a pinned US English formatting profile. Test it
separately with `LC_ALL=en_US.UTF-8` and case 236. The 18 `Sys.localeconv()`
fields follow the pinned GNU R macOS oracle for C and US English. The US
values also match the [glibc 2.39 locale definition](https://github.com/bminor/glibc/blob/glibc-2.39/localedata/locales/en_US).
The C profile uses the oracle's `127` sentinel on every target.
`LC_NUMERIC` starts in C. Monetary startup selects the first nonempty value
of `LC_ALL`, `LC_MONETARY` and `LANG`. An unsupported startup profile falls
back to C. Explicit formatting changes only accept `C`, `POSIX`, `C.UTF-8`
and, on native desktop, `en_US.UTF-8`. An unsupported request warns and
leaves the session unchanged. Android and Wasm start with UTF-8 text and C
formatting. This profile does not implement arbitrary host locales, translated
messages, localized dates or platform-specific mixed `LC_ALL` strings.

Exact UTF-8 expectations in `golden_utf8/` and `error_golden_utf8/` override only
identically named base goldens; all other cases retain their original golden.
The error087 override records pinned GNU R's default `useFancyQuotes=TRUE`
under UTF-8. Its original C-locale straight-quote expectation is preserved.
Normalization commands retain `LC_ALL=C` byte rules independently of the
runtime locale, preserving non-ASCII whitespace. No quote folding is applied. Shard contracts
record the character locale and hash the selected expectations, so results from
different locale profiles cannot be combined as one complete pass.

### Portable character conversion

The Wasm, Android and native runtimes use the same built-in conversion tables.
Use `iconvlist()` to check the portable names before converting files. The
runtime supports UTF-8, explicit little- and big-endian UTF-16 and UTF-32,
ASCII, ISO-8859 parts 1–11 and 13–16, Windows code pages 1250–1258
(`CP1252` and `WINDOWS-1252`, for example), KOI8-R and KOI8-U. The
single-byte converters translate one code point at a time without combining
adjacent characters. An empty encoding name selects the session encoding.

For explicit `iconv()` input, `latin1` maps byte `0x80` to U+0080 and
`CP1252` maps it to U+20AC. For output, GNU R uses the requested spelling
to select an encoding mark. `to = "CP1252"` sets the Latin-1 mark on
non-ASCII output while `to = "WINDOWS-1252"` leaves it unmarked.

The portable build omits legacy multibyte and stateful encodings such as
Shift_JIS, GB18030 and ISO-2022-JP. A conversion that needs an unsupported
codec raises an error on every target, even if the host has that codec.
Convert such files to UTF-8 before importing them. This keeps browser
artifacts small and conversion behavior independent of host libraries.

The checked-in maps use the Python standard library's `encodings` tables.
Run `python3 scripts/generate_iconv_tables.py --check` to verify them, or
omit `--check` to regenerate them. Case `1234_strings_parity` compares
representative conversions with the pinned GNU R oracle.

### Portable runtime boundaries

Cases `1240_serialization_packages` and `1241_runtime` exercise persistence,
host capabilities, locale and session state. The following limits also apply.

- Browser imports and anonymous temporary files have a 1 MiB limit. The
  browser's named file store admits 128 user files and 8 MiB in aggregate.
- Regular file reads use the length at the start of each request. Later
  requests see appends and truncations. A native connection keeps its file
  descriptor across renames. A browser connection resolves its virtual name
  again on each read. Files reporting zero length read as empty, including
  synthetic files on some hosts. Native file connections reject FIFOs and
  special devices except for the Unix EOF device `/dev/null`.
- Compressed connections keep the decoded input until close. Reading a whole
  frame or scanning without a line limit can also require enough workspace
  for the remaining input. A session memory limit can reject these reads.
- Each graphics device budgets 16 MiB for recorded commands across its
  retained pages. A page that exceeded the budget cannot be exported as a
  partial image. The default headless device avoids implicit filesystem
  writes. Use an explicit file device to produce a file.
- UniFFI retains at most 100 completed asynchronous results within 16 MiB.
  Its notification queue has a separate 16 MiB budget and 64 slots. A slow
  listener can miss events. Poll and take results promptly, before eviction.
- Native `PureSession::eval_streaming` delivers admitted output synchronously.
  The listener cannot re-enter the session. Cancellation is cooperative.
  Web and mobile clients receive output across the worker boundary.
- Session environment changes affect R lookups and supported child processes.
  They cannot change the parent process environment or redirect trusted
  helper lookup. A bare tilde expands to the session home directory.
  Trusted Unix sessions can also resolve named users. Browser, Android and
  confined sessions do not query the host account database.
- `memory.profile()` describes objects retained by the Rust arena.
  `gc.time()` tracks elapsed time. The collector uses mark and sweep.
  These counters do not measure process-wide resident memory.
- Scalar replacements can reuse private integer and double storage when
  a reachability check excludes aliases. Other replacements can allocate
  a new vector. Environment bindings and attributes retain reference
  semantics. Use `identical()` to check observable values. The internal
  `named` and `refcnt` diagnostics return a compatibility value of one
  because the tracing collector does not maintain GNU reference counts.
- GNU version 3 input accepts built-in compact integer and real sequences
  over the supported integer range, deferred numeric strings, and typed
  base vector wrappers. The reader bounds string expansion and discards
  optional sortedness hints. It does not load external ALTREP classes.
  Portable output can use a dense encoding of the same values.

## Commands

Run parity only:

```bash
./scripts/conformance_parity.sh --check
```

Run parity and write reports:

```bash
./scripts/conformance_parity.sh --check --report target/conformance-report
```

Run the release-grade gate:

```bash
./scripts/conformance_parity.sh --check --strict --report target/conformance-report
```

Strict mode is intentionally harder than local developer mode: it requires
`Rscript --vanilla` to be installed and fails if any `xfail.tsv` entry remains
active or unexpectedly passes. Local non-strict runs may still skip cleanly when
stock GNU R is unavailable.

Each GNU or Rust case process has a 300-second deadline. Override it with
`--case-timeout SECONDS` or `RPORT_CONFORMANCE_CASE_TIMEOUT`. Progress identifies
the active case and engine without adding bytes to its captured output. On a
timeout the harness cleans up its owned process group, records a failure even
for an expected-failure case, and stops with an incomplete report. The report
lists unattempted cases and sets `execution_complete` to false; it cannot serve
as a completed parity checkpoint. CI uploads this report even when the gate
fails.

The standalone Rust runner writes the runtime's captured bytes directly to
stdout or stderr, including an empty capture and intentional trailing spaces
or newlines. The existing conformance normalization still applies afterward;
exact native/browser console fixtures are separate evidence for emission.

That writes:

- `target/conformance-report/summary.json`
- `target/conformance-report/summary.md`

You can also choose explicit output paths:

```bash
./scripts/conformance_parity.sh \
  --check \
  --json target/conformance-summary.json \
  --markdown target/conformance-summary.md
```

Regenerate the goldens from stock C R (run manually; never part of CI —
goldens are reviewed artifacts, so commit the diff only after reading it):

```bash
./scripts/conformance_parity.sh --regen-goldens
```

It re-runs every `tests/conformance/cases/*.R` and
`tests/conformance/error_cases/*.R` under `Rscript --vanilla`, applies the
harness's normalization (plain output normalization for normal cases, error
normalization for expected-error cases), and rewrites
`tests/conformance/golden_utf8/*.out` and
`tests/conformance/error_golden_utf8/*.out` for the UTF-8 profile. Explicit
`RPORT_CONFORMANCE_CTYPE=C` regeneration writes the base `golden/` and
`error_golden/` directories. It refuses to run without `Rscript` on `PATH` and leaves goldens
untouched whenever stock R misbehaves (a normal case exiting non-zero, or an
error case that stops erroring).

Golden provenance: the checked-in goldens are regenerated locally against a
GNU R trunk build (r90451, "R version 4.7.0 Under development (unstable)").
The required CI gate builds that exact source from commit
`bac583951b728e97b9786804d3b4081f0fe18df5`. Its machine-readable manifest is
`oracle/r-oracle.json`; validation requires a full commit, verifies the source
archive SHA-256, and records the manifest digest beside the installed runtime.
The harness rejects a required-oracle run when `Rscript` lacks that provenance
or reports a different runtime identity. Nightly `release` and `devel`
comparisons are explicitly informational drift probes and cannot replace or
weaken the exact-oracle result.

To install the same oracle locally, run `scripts/install_r_oracle.sh`, prepend
the printed directory to `PATH`, and set `RPORT_REQUIRE_PINNED_ORACLE=1` for a
provenance-enforced check.

## Upstream Core Slices

`scripts/upstream_core_slices.sh` first validates a mechanical import of the
complete 245-file `r-source/tests` tree from the exact pinned GNU R source
commit, including every file's SHA-256 and explicit pass/xfail/skip dispositions
for all 70 top-level `.R`/`.Rin` drivers. It then executes every whole-file
pass/xfail disposition and runs curated excerpts adapted from GNU R's
`r-source/tests/arith.R`, `arith-true.R`, `eval-etc.R`, `conditions.R`,
`any-all.R`, `structure.R`, `complex.R`, `primitives.R`, `eval-fns.R`,
`simple-true.R`, `print-tests.R`, `reg-IO2.R`, and `reg-tests-1b.R`.
Unlike the numbered conformance fixtures, these cases compare live stock
`Rscript --vanilla` output directly against the Rust runtime. They are intended
for evaluator/arithmetic regression work and the release gate:

```bash
scripts/upstream_core_slices.sh --strict --report target/upstream-core-slices
```

Known unsupported upstream expectations belong in
`tests/upstream-core/xfail.tsv` with an owner bead. Passing slices should remain
xfail-free. The unedited full files, immutable inventory, and owned disposition
ledger are under `tests/upstream-r`. A whole-file `pass` or `xfail` row is always
executed; XPASS is a failure. A `skip` row is permitted only with a valid owner
bead and a concrete reason.

If `Rscript` is missing, the default harness prints a deterministic skip message
after validating the imported corpus and returns `0`. `--strict` turns that into
an error and is mandatory in CI and release gates. Those gates additionally set
`RPORT_REQUIRE_PINNED_ORACLE=1`, so an arbitrary local R cannot satisfy parity.

## Pure-R Package Corpus

`scripts/pure_r_package_corpus.sh --check --report target/pure-r-package-corpus`
runs the Android-style pure-R package corpus and writes JSON/Markdown proof.
The corpus covers package metadata discovery, `library()` loading, namespace
exports/imports/S3 directives, DESCRIPTION `Depends`, `packageVersion()`/
`packageDescription()`, namespace-only loading, namespace-qualified access,
source-form package data, explicit `envir` loading, package resource/example
lookup through `system.file()`, DESCRIPTION `Collate` source ordering,
source-form `LazyData`, serialized data policy errors, same-name package
isolation across sessions, and explicit native-code or bytecode package
rejection. The release gate runs this script after the stock-R performance
comparison.

## Safety Testing

Behavioral parity is only half of the release claim; the ownership and
GC layer has its own gates. They run as nightly jobs in
`.github/workflows/nightly.yml` (`miri`, `gc-torture`) — deliberately
not part of the PR bar.

### Miri subset

The nightly object gate runs `cargo +nightly miri test -p r-core --lib` (and
narrower heap/root/id selections) with strict provenance and isolation options
configured in `.github/workflows/nightly.yml`. These are path-specific checks
over the post-split object model, not the retired `rmath` SEXP suite.

These fixtures use real session storage with deterministic paths and omit R
library bootstrap. Native tests retain full base-runtime and default-package
coverage. Full bootstrap remains expensive under Miri. Module and serialization
torture gates provide additional path-specific evidence; their configuration
alone is not a passing result or a whole-runtime proof.

The leak check is disabled for deliberately persistent runtime objects.
See [the object model](rust-r-port-architecture.md#object-model)
for the checked-handle invariants and ownership boundaries.

### GC-torture stress

`scripts/gc_torture_stress.sh` (nightly job `gc-torture`) runs a
deterministic allocation-heavy R case through the conformance runner
with `gctorture(TRUE)` armed — every allocation forces a full
mark/sweep — and compares the normalized output with stock C R running
the same case under the same torture. The job builds against the exact
pinned R oracle and validates provenance with
`RPORT_REQUIRE_PINNED_ORACLE=1`, like the parity gates. A GC bug
surfaces as dropped or corrupted values, so the differential catches
collector damage, not just crashes.

### Compile-fail tests

The pre-split compile-fail suite in `crates/rmath/tests/compile_fail` was
retired with the monolith. Its privacy concern is now structural: computational
crates forbid unsafe code and expose typed `ValueId`/owned-value interfaces
rather than raw SEXP handles. This does not by itself prove GC liveness or R
behavior.

By the same policy as parity numbers: passing Miri results are
path-specific evidence, not a whole-runtime claim. The release-facing safety stance
lives in the README's
[Safety status](../README.md#safety-status).

## Current Status

The checked-in inventory contains the following fixtures. These counts describe
available evidence, not a fresh passing result for the current source revision.
See `docs/capability-evidence.md` for the generated inventory and run the strict
gate for current executable proof.

| Inventory | Count |
| --- | ---: |
| Ordinary conformance fixtures | generated from `tests/conformance/cases` |
| Expected-error conformance fixtures | generated from `tests/conformance/error_cases` |
| Total conformance fixtures | see `docs/capability-evidence.md` / report output |
| Conformance xfail entries | 0 |
| Curated upstream slices | 15 |
| Whole upstream drivers declared expected-pass | 39 |
| Whole upstream drivers marked skip | 31 |

Current domain coverage:

| Domain | Covered behavior |
| --- | --- |
| Parser and scalar basics | Arithmetic, scalar values, comments, infix continuation, parse/deparse/dput/bquote/RDS/unname/expression/mode/storage-mode/tsp/comment-attribute/attr/attributes/dim/length-replacement, repetition helpers, tabulation, findInterval boundary options including single-break edges, serialize version/ascii/xdr header and payload handling including ASCII string escapes, shape-helper, array-creation, and broad parser/runtime smoke cases |
| Evaluator, closures, and control flow | Closures, lexical scope, lazy/default args, missing args, loops, and evaluator visibility/control-flow checks |
| Vectors, lists, attributes, and objects | Vectors, typed vector constructors, lists, names, name-preserving repetition, list/complex repetition, named and ordered mixed-list unlisting, recursive unlist control, typed rle/inverse.rle, raw-vector serialization roundtrips including ASCII hex-byte payloads, subsetting, factors, explicit missing factor levels, generated factors, factor coercion, factor summaries, interval cutting, ordered factors, ordered comparisons, interaction factors, releveling, droplevels, class/attribute replacement, matrices, data frames, S4 slots, and grouped object helpers |
| Base functions, conditions, and platform helpers | Sorting/set helpers, output capture, conditions, search-path/environment helpers, options, file/temp/path helpers, connections, platform state, `.Internal` dispatch, non-GNU alias absence semantics, live environment-variable read/write parity with `Sys.setenv`/`Sys.getenv` and `scan(text=)` parsing, and stock `as.character` double formatting at 15 significant digits with condition print rendering |
| Stats, math, and RNG | Numeric summaries, distributions, beta/F TOMS 708 branches, beta tail/log flags and quantile/CDF roundtrips, arithmetic edge cases, complex hyperbolics, complex QR decomposition and its coefficient/Q/R/X/qy/qty surface, `sample`/`sample.int`, pmin/pmax missing-value and character coercion semantics, typed cumulative extrema, typed cumulative sum/product NA semantics, typed `diff()` integer/logical and overflow semantics, array margin summaries, aggregate/tapply/by grouped summaries, and summary-vector parity |
| Packages, namespaces, and S3 | Package namespace and S3 fixtures, `system.file()`, S3 method-export absence, and the pure-R package corpus gate |
| Graphics and Android embedding | Base graphics layout state and external graphics dispatch smoke; broader graphics parity remains tracked separately |
| Error semantics | Missing argument, `stop`, `stopifnot`, sampling errors, matrix-helper validation, dmultinom validation, match/char-expand/sprintf/read.fwf/gcinfo/gctorture2/function-lookup expected errors, serialization input validation, internal dispatch errors, `relevel()` validation, parse errors rendered like Rscript (`unexpected ')' in "<context>"`, `unexpected end of input`), and selected platform expected errors |

The generated report is the source of truth for exact current counts. Do not
hand-edit release numbers without rerunning the report command.

The inspected October 5 checkpoint at `4a892f00` observed 12/15 curated slices
passing and 12 whole drivers passing, with 26 whole-driver failures, 31 skips and
`utf8.R` unfinished. See [the execution evidence](capability-evidence.md) for the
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

## Status Policy

- `pass`: stock C R, checked-in golden output, and the Rust runtime agree after
  deterministic normalization.
- `fail`: behavior differs and must be fixed or added to `xfail.tsv`.
- `xfail`: accepted known gap with an owner bead and reason.
- `xpass`: stale expected failure; remove it from `xfail.tsv` or update the
  owner bead.

Release gates run with `--strict`, so `xfail` debt is not shippable. Temporary
expected failures are useful while developing a slice, but a release-quality
claim must either fix the behavior or explicitly remove the case from the gate.

`xfail.tsv` rows are tab-separated:

```text
case_id<TAB>owner_bead<TAB>reason
```

## Release-Gap Tracking

The parity suite is strong enough to catch regressions in the covered surface,
but it is not a full R compatibility claim. The original release-gap beads for
the Android-ready slice are closed:

- `rport-az2r`: base language parity top-50 gaps
- `rport-x3pp`: S3 release parity beyond the first registry slice
- `rport-dgn7`: stats, RNG, and numeric fidelity release slice
- `rport-ifek`: pure-R package corpus smoke test
- `rport-c6ap`: graphics path release quality
- `rport-89pz`: Android UniFFI release surface hardening

Broader GNU R compatibility still requires new scoped beads before it can be
claimed: full upstream test expansion, compiler/bytecode/lazyload depth, full
methods/S4 coverage, complete graphics/device behavior, and host/native package
policy. New behavior should land with a stock-R fixture whenever possible. If
exact stock-R parity is intentionally out of scope for Android, add a policy
note and an owner bead instead of silently broadening claims.

## Unsupported Surface Ledger

This ledger keeps the release claim explicit. It is not a substitute for bead
tracking; any row that moves from policy/status documentation into implementation
work needs a scoped bead and a stock-R or target-specific gate.

| Surface | Current stance | Owner bead | Proof or gate |
| --- | --- | --- | --- |
| Full GNU R compatibility | Not claimed by the Android release subset. All top-level upstream tests are now pinned and dispositioned; curated slices are green while the full files remain explicitly owned work. | `rport-2gpp.1` through `rport-2gpp.5` | `scripts/conformance_parity.sh --check --strict`, `scripts/upstream_core_slices.sh --strict` |
| WASM interpreter embedding | Exposed through `r-wasm` over `r-runtime`; `r-uniffi` remains the native/mobile worker surface. Browser capability is still bounded by the Rust implementation ledger. | `rport-flq8`, `rport-mczh` | `scripts/wasm_toolchain_check.sh` |
| Native/compiled package loading | Intentionally rejected for Android-style embedding until a host-specific native extension policy is implemented. Pure-R packages are the release surface. | `rport-ku08`, `rport-rmbf` | `scripts/pure_r_package_corpus.sh --check` |
| Random number streams | The [default Mersenne Twister probe](../tests/conformance/cases/534_mersenne_twister_default_stream.R) and [generator controls](../tests/conformance/cases/1223_random_kinds.R) check seeded output, state restoration, seven uniform generators and five normal generators. Normal draws use formatted precision. Coverage does not establish universal bitwise equality. | [Compatibility review](compatibility-review.md) | Compare both fixtures with the pinned GNU R oracle. |
| Host UI, network, and native devices | Policy constrained outside the mobile/headless release surface. Unsupported devices or host calls should fail cleanly instead of silently pretending to work. | `rport-a5w7`, `rport-h0jm` | Platform/global scans plus targeted conformance fixtures |

## RNG Policy

RNG state is session-owned, reproducible within a session, and isolated across
parallel sessions. The R-level surface (`set.seed`, `RNGkind`, `runif`,
`rnorm`, `rbinom`, the `r*` sampler family, `sample`) is a port of stock R's
`RNG.c`/`random.c` dispatch: all eight RNG kinds, string-argument validation
with stock error messages, `.Random.seed` round-tripping, and the
Mersenne-Twister default. The `r-math` distribution samplers draw from the same
session stream via a uniform hook, so seeded sequences match stock R 4.6.1
bit-for-bit on the default kind.

Known divergences from stock R 4.6.1:

- `gc()` reports live arena slots as Ncells and tracked vector payload in
  eight-byte units as Vcells. MiB columns round up to tenths. Triggers measure
  allocations since the last sweep and live payload bytes. The optional limit
  column reflects host caps. These counters exclude allocator overhead and
  external resources. Collection happens at the next safe point, so the
  snapshot can include unreachable objects. `reset=TRUE` resets both peaks.
- `gc.time()` enables per-session timing. The initial totals are zero.
  After a timed collection the third field gives cumulative elapsed seconds.
  CPU times are unavailable and reported as `NA`. Passing `FALSE` pauses
  measurement and preserves the accumulated duration.
- `.Internal(inspect(x))` provides a shallow type and length summary and
  returns the object invisibly. GNU allocator internals and recursive dumps
  are outside the portable contract. As in GNU R without memory profiling,
  `capabilities("profmem")` is false, `tracemem` and `untracemem` report
  unavailable profiling, and `retracemem` returns `NULL` invisibly.
- RNG warnings render as `Warning message:` blocks without stock's
  `In <call> :` attribution line, matching the port's `warning()` builtin.
- Error attribution for `set.seed`/`RNGkind` validation renders as
  `Error: <message>` (stock prefixes `Error in <call> :`); the message text
  itself matches stock.
- `RNGkind("user-supplied")` and `normal.kind = "user-supplied"` error like
  stock with no dynamic user generator registered; `sample(kind = "Rounding")`
  is accepted (and warned about) but `sample()` still uses the rejection
  sampler.

Conformance fixtures avoid asserting exact random streams unless the result is
deterministic by construction, such as zero-weight sampling. This keeps the
parity gate focused on stock-R behavior contracts: shape, type, replacement
rules, probability validation, tail/log flags, and numeric edge handling.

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
[execution receipt](ci-checkpoints/portable-namespace-9dd351f9.json) and
[acceptance details](runtime-ownership-acceptance.md#portable-package-integration-checkpoint-2026-10-05).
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
[commit-bound execution receipt](ci-checkpoints/package-showcase-6823f00e.json)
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

## Trusted Unix process calls

Only native sessions that explicitly enable host process access can start
commands. Browser files, Android and path confinement override that opt-in.
On Unix, `system()` accepts shell code. As in GNU R, `system2()` quotes the
executable and redirection paths, while `args` and `env` participate in shell
parsing. Use `shQuote()` on literal arguments. Never pass untrusted shell
expressions or grant process access to an untrusted script.

Synchronous calls capture child output before returning. Separate stdout
and stderr pipes preserve the contents of each stream. Request both with
`stdout = TRUE, stderr = TRUE` for a single ordered stream. Background calls
inherit the parent streams and return immediately. A timeout applies to
the launched process group. The portable runtime does not emulate a
terminal or forward interactive console signals.
