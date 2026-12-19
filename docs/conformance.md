# Conformance Dashboard

`scripts/conformance_parity.sh` compares the Rust runtime against stock C R.
It is the release-facing proof that a checked-in fixture behaves the same in
both engines.

On 2026-12-19 (`73f3a97c9`, [CI #50457328070](https://github.com/bernaferrari/R-rust/actions/runs/50457328070)),
the full strict conformance run against the pinned GNU R 4.7.0 r90451 oracle
(`RPORT_REQUIRE_PINNED_ORACLE=1`) passed **1,309/1,309 (100%)** curated cases
with zero failures, xfails, or skips, alongside **15/15** curated upstream GNU
R slices, **10/10** whole-script diff checks, **35 pass / 16 xfail / 19 skip**
whole upstream GNU R drivers (**51/51** runnable exiting `0`, **35** byte-exact
under `--strict`, **50/85** combined strict passes with zero unexpected
failures, plus `reg-translation.R` among the 19 skips exiting `0` — `52/70`
total exiting `0`; current dispositions in `tests/upstream-r/dispositions.tsv`
reflect `PCRE.R`, `lapack.R`, `reg-S4-examples.R`, and `reg-tests-2.R` moved
from `skip` to `xfail`, verified through
[CI #50525816837](https://github.com/bernaferrari/R-rust/actions/runs/50525816837)), **99.5%**
exported-symbol coverage across the default 7 packages (**99.0%** `base`,
**100%** `stats`, `graphics`, `grDevices`, `utils`, `datasets`, `methods`),
and **99.6%** across all 13 standard packages (**12/13 packages at 100%**,
including `grid` 249/249 and `parallel` 38/38), with release `r-wasm` compiling
cleanly for `wasm32-unknown-unknown`. See
[docs/compatibility-review.md](compatibility-review.md) for the full
per-package export census and upstream driver breakdown.

Earlier 2026 checkpoints (including the 2026-10-25 curated pass, October 5
integration checkpoints, and September 9 pre-split `r-embed` regression diary)
are archived verbatim in
[`history/conformance-log-2026.md`](history/conformance-log-2026.md).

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
[Evidence over percentages](../README.md#evidence-over-percentages).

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
| Whole upstream drivers declared expected-pass | 35 |
| Whole upstream drivers marked xfail | 12 |
| Whole upstream drivers marked skip | 23 |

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
hand-edit release numbers without rerunning the report command. Historical
October 5, 2026 and earlier slice-gate notes are archived in
[`history/conformance-log-2026.md`](history/conformance-log-2026.md).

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
session stream via a uniform hook, so seeded sequences match stock R bit-for-bit
on the default kind (originally verified against R 4.6.1; the current oracle is
pinned GNU R 4.7.0 r90451).

Known divergences from the pinned GNU R 4.7.0 r90451 oracle (originally
cataloged against R 4.6.1):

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
  stock with no dynamic user generator registered; `sample.kind = "Rounding"`
  (via `RNGkind`/`set.seed`) is accepted with the
  `"non-uniform 'Rounding' sampler used"` warning and switches both unweighted
  sampling (`r_core::rng::unif_index`) and Walker weighted sampling
  (`walker_sample_pure` in `crates/r-stats/src/random.rs`) to the rounding
  branch via `heap.rng.sample_kind_rounding`.

Conformance fixtures avoid asserting exact random streams unless the result is
deterministic by construction, such as zero-weight sampling. This keeps the
parity gate focused on stock-R behavior contracts: shape, type, replacement
rules, probability validation, tail/log flags, and numeric edge handling.

## Historical Conformance Log

Dated September and October 2026 regression diaries, superseded pre-split
`r-embed` commands, and earlier integration checkpoints have been moved
verbatim to [`history/conformance-log-2026.md`](history/conformance-log-2026.md).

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
