# Remaining R work in Blood

## Current validation

Blood 0.0.25 passed `blood check --all-errors` and built the CLI,
upstream driver and verifier in release mode. All 765 tests ran and passed. Lint reported 123 warnings
and no errors. Of those warnings, 101 concern public APIs without CLI
callers, 15 concern cloning in loops and seven concern error handling.
The interactive debugger stopped, accepted a local assignment, stepped and
returned the updated result. Line chart and heatmap PNGs were byte-identical
to the prior render. The [density plot](../examples/density.R) exercises
the new scatter smoother and Lab palette. The [clustering example](../examples/clusters.R)
compares the merge heights and labels returned by `hclust` and `agnes`
before drawing both trees. Both paths use the same linkage implementation,
so their agreement checks object conversion and drawing.

The verifier matched **1,309 of 1,309** unchanged conformance cases.

- 1,212 matched byte for byte, including `532_factor_group_generic_ops`.
  R compares a scalar left factor as a character label against the right
  factor when its levels contain no missing value. Longer factors still
  require compatible level sets.
- 96 matched after whitespace normalization.
- One expected error, `089_constr_optim_infeasible`, matched after the
  [shared diagnostic normalization](../../scripts/conformance_parity.sh)
  joined a wrapped message and removed the Rscript termination line.
  The verifier reports this separately and checks the call and message.

The [runtime runner](runtime.sh) supplied the bytecode, LOESS and BFGS
inputs for all **110 runtime fixtures**. Each exited with status zero.

All **68 top-level scripts** in the [pinned corpus](../../tests/upstream-r/README.md)
at revision `bac583951` returned zero in isolated sessions. This checks
exit status. It does not compare complete output or guarantee that every
optional block ran. In particular, `tools:::checkAPI()` checks the guest
routine registry and arities, without auditing C headers or manuals.

Eight of the nine previously observed early exits now reach the end with
their prerequisites supplied.

- `internet.R`, `internet2.R`, `sockets.R`, `libcurl.R` and `CRANtools.R`
  use captured public HTTP responses, including a compressed package
  index, a real 404 and CRAN check databases. These tests exercise the
  guest URL, download and socket APIs. Transport, DNS and TLS remain
  outside the interpreter.
- `reg-examples3.R` loads MASS, survival, cluster and Matrix. Selected recommended
  package routines, datasets and examples are available. The bundled
  introductory examples differ from the complete GNU R package manuals.
- `reg-translation.R` uses French and German source catalogs. The UTF-8
  guest also reaches the last assertions of `reg-encodings.R`.

`PCRE.R` exits at its native JIT check. Blood's portable regex engine
reports that capability as unavailable. [Portable regex checks](regex.R)
exercise the guarded patterns on large inputs and check match positions
and replacements. The evaluator keeps one compiled Perl pattern up to
2,048 source bytes per session for `grep`, `grepl`, `sub` and `gsub`.
Pattern text, case folding and byte mode must all match. Within a call,
adjacent identical text subjects can reuse a warning-free result. Missing
values, byte-mode operations and raw string payloads bypass that shortcut.
A separate diagnostic run of all 20 benchmark loops
after the guard completed on the portable matcher. Neither run measures
JIT performance.

On this machine the 20 loops took a median of 16.49 seconds before the
reuse changes and 1.60 seconds after. This was three alternating pairs
of release CLI runs using the host timer, the same benchmark body and
25 million evaluator steps per invocation. Printed outputs matched byte
for byte. Guest timing values are deterministic. The repeated patterns
and subjects make this a favorable case for reuse, so the speedup does
not predict performance on unrelated inputs.

The runner also provides all 12 previously missing examples requested by
`reg-examples1.R` from the source manuals. These include seasonal model
diagnostics, factor analysis, contrasts, help searches, package news,
font queries and file classification. The guest does not provide `lsof`
or the optional `microbenchmark` package. The script reports that and
runs its ordinary timing fallback.

### Live HTTPS smoke test

[The opt-in live test](live-http.sh) runs separately from the pinned
scripts. It fetches a real data file and a 404 through the Blood CLI,
then checks guest reads, status handling, preservation of an existing
destination and isolation from unregistered URLs. Run from `blood/` with
`RBLOOD=./rblood sh migration/live-http.sh`. The live step depends on DNS,
the TLS trust store, network access and availability of the upstream site.
Keep captured responses for reproducible comparisons. Neither mode gives
R code unrestricted network access.

### Reproducing the runs

Run from the Blood package with a local GNU R source tree at `../r-source`
or set `R_SOURCE`. The [capture step](capture-http.sh) uses curl to fetch
public fixtures into a new directory. Keep that directory to repeat the
same run offline. Omit `R_HTTP_CACHE` to run without those responses.
The five network scripts will then take their offline exits.

```sh
work=$(mktemp -d)
blood build --release -o "$work/rblood"
blood build rblood.upstream.main --release -o "$work/driver"
blood build rblood.verify.main --release -o "$work/verify"
"$work/verify" > "$work/conformance.tsv"
export RBLOOD="$work/rblood" RBLOOD_DRIVER="$work/driver"
sh migration/runtime.sh "$work/runtime"
sh migration/capture-http.sh "$work/http"
R_HTTP_CACHE="$work/http" sh migration/upstream.sh "$work/results"
"$RBLOOD" migration/regex.R
```

The [upstream runner](upstream.sh) imports the pinned fixtures, graphics
and statistics demos, source manuals, news, translations,
TeX files and license into the guest filesystem. It saves stdout and
stderr separately. The [Blood driver](../upstream.blood) supplies the GC
prelude for `gct-foot.R` and the guest command for `test-system.R`.
The CLI allows 25 million evaluator steps per upstream script.

The upstream `utf8-regex.R` script completes, including named captures,
matrix extraction and replacement. `utf8.R` exceeds the default five million
steps and completes with `--max-steps 25000000`. The `reg-IO2.R` script
also completes with `--import ../r-source/tests/WinUnicode.dat /WinUnicode.dat`.

The unmodified `demos2.R` completes when supplied with the five demo
scripts. Run this command from the Blood package with a local source tree.

```sh
./rblood \
  --import-dir ../r-source/src/library/graphics/demo /rport/builtin-library/graphics/demo \
  --import-dir ../r-source/src/library/stats/demo /rport/builtin-library/stats/demo \
  ../r-source/tests/demos2.R
```

The demo run exercises family link lookup, linear and generalized linear
model diagnostic plots, expression replacement in function bodies, and the
helical valley and Rosenbrock minimizations. A successful run exercises the
plot commands without comparing rendered pages with GNU graphics devices.

The upstream `primitives.R` script completes. It checks S3 dispatch, base
primitive enumeration, S4 registration and argument names. The pinned distribution tests exercise log
probabilities, quantiles and limiting cases. The local checkout and the
pinned revision can have different tolerances.

`reg-large.R` exercises long vector updates, lists, repeated raw matrices
and ranks without allocating dense storage for billions of values. The
LOESS prediction path checks the signed workspace limit before evaluating
standard errors for large interpolation fits.

The bytecode copy-on-write contract needs `functions` loaded
from `gnu-bytecode-string-literals.rds`. The compiled closure and LOESS
generators need the guest directory `/home/r/crates/r-runtime/tests/fixtures`,
with `loess-native-outputs-input.R` imported for LOESS. These runs only
checked exit status. An earlier comparison of the LOESS output against
the checked-in kernel JSON found agreement within 4e-16 for 13 vectors.

The [BFGS fixture harness](../optimization/vmmin_tests.blood)
registers a Blood implementation of the fixture callbacks with the guest
loader. It runs the original R driver, checks the returned optimum, and
compares all six outputs with `optim` on the same objective. Both paths
share the search algorithm. This comparison checks the two callback
interfaces and cannot independently establish numerical parity with GNU R.

The [command harness](../io/upstream_command.blood) registers a Blood
equivalent of the external command used by `test-system.R`. It uses
virtual time for delays. The standard CLI session has no test commands.
`reg-win.R` exercises headless graphics, shared progress handles, hexadecimal
formatting and binary downloads. `classes-methods.R` completes. The
`reg-packages.R` script builds a source archive, installs and loads an S4
package, checks its methods and inspects generated documentation. It
exits early when the external `Pkgs` directory is absent. The standalone
count includes that exit. With the `Pkgs` directory supplied, the script
checks replacement of a symlinked installation, verifies the parse
locations of three intentionally broken packages, loads six valid packages
and checks their installed paths. The guest `R CMD check` generates the
example script and failure log for `PR17501.Rcheck`. The package script
also checks S3 exports and package documentation parsing. The guest checker covers
installation, loading and examples. Full documentation, dependency
and package test checks remain open.

With `--import ../r-source/tests/eval-fns.R /eval-fns.R`,
`eval-etc.R` completes. The companion `eval-etc-2.R` uses the built-in
subset of Matrix. The evaluator supports sparse matrix construction and
S4 dispatch for the covered operations.

`reg-tests-2.R` completes with both data files imported,
including the identity-link Poisson fits with coefficient starts and step
reduction.

```sh
./rblood --import ../r-source/tests/arima.rda /arima.rda \
  --import ../r-source/tests/EmbeddedNuls.csv /EmbeddedNuls.csv \
  ../r-source/tests/reg-tests-2.R
```

Registered stats routines now dispatch by symbol. Previously the k-means
handler intercepted unrelated C and Fortran calls. The LOESS tests compare
40 groups of outputs against the GNU R RDS fixture, including influence
matrices, diagnostics and unused buffer tails in one to four dimensions.
Additional tests cover tree reconstruction, clustering histories, the
Levinson recursion, Holt-Winters, STL and contingency tables. The native
interface names indicate the R calling convention. These kernels run in
Blood. Registration alone does not guarantee a complete implementation.

Public LOESS fits and predictions use the same kernel for one to four
predictors. Tests compare weighted two-predictor fits, uncertainty estimates
and serialized interpolation trees with the stored GNU results. Interpolated
predictions reuse the saved surface. Direct predictions and standard errors
still need the training data and smoothing parameters.

The registered smoothing spline routine uses the public fitter’s banded
system and search. Public `supsmu`, `ppr` and the registered smoothing
routines share the running linear smoother. Projection pursuit supports
matrix and formula inputs, weighted multiple responses, forward fitting,
backfitting, pruning and spline smoothers with fixed target degrees of
freedom or generalized cross-validation. Saved fits use the compact model
layout understood by `pppred`.

The five-observation SMART regression checks the response scale, both loss
entries, fitted values and the sequence of 16 smoothing passes. The two
loss entries differ from the reference by less than 4e-18. Three
predictions in the separate two-response GNU example differ by one unit in
the last place. The native adapter writes residuals into the first part
of `sp` and uses local Blood storage for the other temporary arrays. It
does not reproduce the final contents of all Fortran scratch buffers.

The registered Burg and Yule–Walker routines handle multiple series and
return the selected coefficients plus covariance, partial correlation
and AIC values for each order. The public `ar()` interface uses those
routines for matrix inputs and `predict.ar()` applies the selected lag
matrices. Forecast standard errors for multiple series remain missing.
The two-series Burg regression checks the pinned coefficients within
2e-14 and the scores within 2e-13. Tests also cover order selection,
residuals, a coupled Yule–Walker system and undersized buffers.

The printing changes added six successful scripts covering callbacks on
attributes and list elements, print methods, matrix labels, tables, digits
and vector limits. The script checks measure exit status. The unit tests
also check callback errors, label output and restoration of session defaults.

The previous batch added 15 successful runtime scripts. They exercise integer
overflow in compiled callbacks, raw character data and encoding marks across
garbage collection, error messages with invalid bytes, calling handlers,
condition ownership, and the visibility and call information returned by
`try()`. The [help index](../packages/help_aliases.blood) contains 4,404
alias entries from 13 standard packages. The [Blood generator](help_index.blood)
reads the pinned GNU R manuals. Rendering help pages remains outside this
lookup implementation.

## Earlier validation at `597d49c13`

The Blood validation phase has been executed with Blood `0.0.25` (Cargo/Rust
checks skipped for Blood-only changes per `blood/AGENTS.md`):

- `blood check --all-errors`: `ok: check` (exit 0, 0 errors, 0 refusals)
- `blood lint`: exit 1 due to warnings only, 0 errors (`100` `unwired_export` on public `Session.*` embedding API methods, `7` `clone_in_loop`, `5` `silent_catch`, `5` `unused_local`, plus advice items — audited prior to Phase 6)
- `blood test`: `435/435` passed (`0` failed, `0` skipped, `0` refused; includes 4 new PCRE2 unit test groups in `vectors/pcre_tests.blood`)
- `blood build --release -o /tmp/rblood_audit` and `blood build rblood.verify.main --release -o /tmp/verify_audit`: both built cleanly (temp binaries removed after verification)
- Shared R conformance suite (`verify` across 1,309 fixtures = 1,241 `cases/` + 68 `error_cases/`):
  - **1,301 / 1,309 matched (99.4% total; 99.9% of 1,302 portable non-stale cases)**
  - `1,207` byte-exact (92.2%), `94` normalized (7.2%), `3` different (0.2%), `5` status (0.4%)
  - All 8 remaining non-matches:
    - 5 host-only OS/subprocess/GUI exclusions: `158_system_stream_stdout`, `159_system_intern_stdout`, `160_system_status`, `223_system2_stdout`, `error_cases/078_file_choose_cancelled`
    - 2 documented stale/contradictory goldens: `532_factor_group_generic_ops`, `error_cases/089_constr_optim_infeasible`
    - 1 deferred 1-ULP precision difference: `1222_distribution_edges` (`qtukey(0.999, 4, 21, nranges = 2)` gives `6.805102394132` vs golden `6.805102394133`, matching GNU R `qtukey.c`)
- Upstream GNU R test suite (`r-source/tests/*.R`): **9 / 69 → 26 / 69 passing (+17)**
  - Passing (26): `PCRE.R`, `any-all.R`, `arith-true.R`, `arith.R`, `array-subset.R`, `complex.R`, `conditions.R`, `d-p-q-r-tests.R`, `datasets.R`, `datetime.R`, `demos.R`, `download.file.R`, `eval-fns.R`, `iec60559.R`, `lapack.R`, `method-dispatch.R`, `p-r-random-tests.R`, `r-strict-tst.R`, `reg-BLAS.R`, `reg-IO.R`, `reg-encodings.R`, `reg-examples3.R`, `reg-translation.R`, `simple-true.R`, `structure.R`, `timezone.R`
- Runtime contract fixtures (`crates/r-runtime/tests/fixtures/*.R`): **48 / 110 → 58 / 110 passing (+10)**

### Phase 6–7 upstream & contract milestones (6A–6F, 7A–7D)

- **6A–6F (`eacd5df1d`..`50587e5f6`)**: `9 → 24/69` upstream tests, `48 → 54/110` contract fixtures, `431 → 435/435` unit tests (including `vectors/pcre_tests.blood`) — complex `svd`/`La.svd`/`atan2`/`cumsum`/`cumprod`, raw-byte `\xNN`/octal string literals, `predict_terms`, partial/weighted residuals, implicit S4 generic signatures, S3 `@` & `inherits()` `nameOfClass()` dispatch, `read.table` `fill`/`blank.lines.skip`/implicit headers/complex/`comment.char`/`colClasses` offset, `summary.warnings`, `close(pb)`, built-in palettes, `rep_len`, `list`/`expression` comparisons, `symbols()`, `curve()`, `toTitleCase`, PCRE2 ASCII `\w`/`\b` without `(*UCP)`.
- **7A (`44f42ffa2`)**: `54 → 56/110` fixtures (`warnings-summary-public`, `nan-payload-classification`) — `dgeom(x, prob = 1)` boundary, `solve` NA/NaN handling, weighted/zero-weight `regression_influence`, `read.table` whitespace scanner (`quote`, `comment.char` outside quotes, `allowEscapes`), latin1/UTF-8 equality & `identical()`, `tools::showNonASCII`, `rbind` 0x0 `data.frame`, `aggregate.ts`, `[.warnings`, `list == atomic` recycling warning, complex `is.nan()` per component, PCRE2 `(*UCP)`/`(*UTF)`/`(?xx)`/`(?aW)`/`\p{}`/`\k<name>`.
- **7B (`f31c0a214`)**: `raw` comparisons, `solve` NA in `a`/`b`, `seq()` partial matching (`length.out`/`along.with`), `gregexpr` named capture attributes, full `influence.measures()` `infmat`/`is.inf`, `aperm` `dimnames.names`, `diag()` on 1D arrays.
- **7C (`e1d2784fc`)**: `24 → 25/69` upstream (`lapack.R`), `56 → 57/110` fixtures (`pcre-alpha-assertion-contract`) — `chol(..., pivot = TRUE)` rank-deficient warning, PCRE2 `prev_char_start` & `missing closing parenthesis`, `iconv(..., sub = "byte"|"Unicode")`, `tools:::C_Renctest`, `tools::delimMatch`, `lm` integer `row.names` coercion, `pgamma(Inf, ..., scale = Inf)`, `base::append()`, `diag<-`.
- **7D (`597d49c13`)**: `25 → 26/69` upstream (`d-p-q-r-tests.R`), `57 → 58/110` fixtures (`perl-class-family-contract`) — `iconv(..., sub = "c99")`, `summary.infl`, `pgamma(Inf, ..., scale = Inf)` early return, `"Autoloads"` environment lookup, `kronecker(..., make = ...)` partial matching, PCRE2 Unicode 14.0 `U+0870..U+088F` for `(*UCP)\w` and `\p{L}`.

## Current source inventory

| Surface | Reference entries | Routed in Blood | Remaining source gaps |
| --- | ---: | ---: | --- |
| GNU internal functions | 561 | 559 (99.6%) | [2 Windows-only names](remaining-internal.tsv) |
| Package routines | 445 | 397 (89.2%) | [48 fork/TclTk/GUI/process/HTTPD entries](remaining-native.tsv) |
| Previously absent public primitives | 20 | 20 (100%) | Routed and validated via `blood test` + `./verify` |

For internals, the scan matched every name in [the catalog](../eval/catalog.blood)
against [internal dispatch](../eval/internal.blood), [adapter signatures](../eval/signatures.blood),
[extra internals](../eval/internal_extra.blood), [distribution families](../eval/internal_math.blood)
and the four syntax handlers for `Recall`, `eapply`, `withVisible` and `NextMethod`.
The two unimplemented Windows entries are `mkjunction` and `shell.exec`.
The session-local implementations of commands, pipes, sockets, URL responses,
file selection, and dynamic loading count as routed. They have explicit
[limits on host interaction](../README.md#guest-commands-and-connections).
These counts measure dispatch coverage. They do not establish behavior parity.

For package routines, the scan strictly matched `(package, interface, symbol, arity)` in
[the standard routine table](../routines/catalog.blood) against [native.tsv](native.tsv).
The table covers every listed registration for `stats`, `methods`, `graphics`,
`grDevices`, `splines` and `datasets`. The [device adapters](../routines/grdevices.blood)
route X11 and Quartz to headless screens and translate bitmap parameters
into guest file operations. The 48 unmatched entries comprise 20 in
`parallel` for fork and file descriptor IPC, 20 in `tcltk`, four in `utils`
for GUI editors and viewers, and four in `tools` for processes and HTTP.

### Newly added Blood modules in this pass

- Internals & runtime: `eval/hashtab.blood`, `eval/internal_extra.blood`, `eval/standard_extra.blood`, `eval/statistical.blood`, `eval/stats_helpers.blood`, `eval/stats_extended.blood`, `vectors/abbreviate.blood`, `io/archive.blood`, MD5/SHA-256/CRC-32 in `io/checksums.blood`, `dtukey` in `tukey.blood`/`distributions.blood`.
- Routine adapters: `routines/stats_ts.blood`, `routines/stats_smooth.blood`, `routines/stats_models.blood`, `routines/stats_testing.blood`, `routines/methods.blood`, `routines/tools.blood`, `routines/utils.blood`, `routines/grdevices.blood` and extended `routines/graphics.blood`.
- Graphics & models: `graphics/contour.blood`, `graphics/bitmap.blood` (pure Blood PNG/BMP encoders), `numeric/models_extra.blood`, `tables/ftable.blood`, `stats4` in `packages/description.blood`, expanded `packages/exports.blood`, `predict.glm(..., type = "terms")`, and non-BFGS `arima()` optimizer acceptance.
- ALTREP: `sorted_fpass` now runs lazily on compact ranges, wrapper flags, custom `sorted` hooks and chunked `region_summary` before falling back to materialization.
- Parity & PCRE2 tranche (`1,179` → `1,301 / 1,309`): pure-Blood backtracking PCRE2 engine (`vectors/pcre.blood` covering verbs, lookarounds, conditionals, marks, limits and compile diagnostics), GNU R `cpoly` polynomial roots, GNU R `deparse.c` `DeparseBuf`, explicit `Value.utf8` encoding marks with `sprintf`/`strsplit`/`regmatches<-` parity, POSIX leftmost-longest capture matching, S3/S4/condition/traceback/`#line` parse-directive parity, `options(save.defaults = ...)` fix, `as.environment("package:<pkg>")` attachment, `tools::.print.via.format`/`utils:::print.bitstring`, and `Jump` propagation through `unserialize` `refhook` callbacks.

## Current implementation and limits

| Area | Implemented in Blood | Remaining work |
| --- | --- | --- |
| Evaluator and VM | [Signatures](../eval/signatures.blood), [argument adapters](../eval/adapters.blood), recursive mapping with forwarded promises, constant pools, [multiline debugging and instruction stops](../eval/debugger.blood) | Validate promise forcing, argument defaults, nonlocal transfers, visibility and source references. Constant insertion expects a named buffer. Instruction profiling counts executions instead of timer samples. |
| Packages and methods | [Routine registry](../routines/registry.blood), [live namespace registration](../packages/registration.blood), package export candidates, [local package checks](../packages/check.blood), S4 class cache, S3 dispatch and method forwarding | Supply the remaining routines and exported closures, complete S4 metadata and method selection, and cover more installed namespace directives. Guest native library loading is outside the current interface. |
| SEXP and streams | [Pairlist cell streams](../sexp/cell_stream.blood), promise and dots attributes, binding metadata, graph references and [cyclic attribute archives](../sexp/attribute_graph.blood) | The direct host reader handles dotted pairlist roots. Dense evaluator lists cannot preserve every nested improper tail or arbitrary cycle. Live resources need reconstruction. |
| ALTREP | [Shared writable guest mappings](../altrep/mapped_writes.blood), registered classes, [lazy windows](../altrep/windows.blood), scalar run transforms and [bounded reductions](../altrep/reduce.blood) | General operations can still require dense expansion. Version 3 custom streams require a matching reader. Guest mappings do not expose host pointers. |
| Numerics | [Complex QR](../numeric/complex_qr.blood), [complex SVD](../numeric/complex_svd.blood), [linear systems](../numeric/lapack.blood), [spline bases and prediction](../learning/spline_basis.blood), [principal components](../eval/princomp.blood), [stream jumps](../random/streams.blood) and rank samplers | Compare numerical tolerances, pivots, basis phases, degenerate inputs, tails and seeded draws. Sparse spline designs and many stats routines remain open. |
| Graphics | [Recorded drawing commands](../graphics/display.blood), [graphics wrappers](../routines/graphics.blood), HCL, convex hulls, SVG, PDF, PostScript, PNG, BMP and headless screens | Complete device operations, additional bitmap formats, interactive events, font metrics, transforms and display list fidelity. |
| Guest I/O | [Session input, timing and compression](../io/portable.blood), [path search](../io/glob.blood), raw search, file times and command arguments | Extend archive connections, time limits, locale and timezone support. Network, subprocess and GUI APIs need explicit host integration. |

## Original inventory


Source audit at [9b477f14c](https://github.com/bernaferrari/R-rust/tree/9b477f14c). Start with **argument and binding inspection, missing base generics, and the internal dispatch table**. These affect interpreted code, imported bytecode and package closures together. This is a source inventory. No interpreter, fixture or oracle was run.

| Surface | Reference | Gap found by inspecting Blood |
| --- | ---: | --- |
| GNU public primitives | 211 names | 20 absent from the evaluator entry points |
| GNU internal functions | 561 names | 403 without an internal route, including 281 names with a Rust resolver |
| Rust bootstrap names outside its GNU internal list | 431 names | 70 absent, including all 20 missing GNU public primitives |
| Native registrations mirrored by Rust | 445 entries | 442 without an explicit Blood adapter |
| Exports from seven packaged namespaces | 1,463 package and name pairs | 982 without a same-name Blood entry point |

The rows overlap. A missing adapter can affect many exported closures. A function implemented directly in Blood may work without the corresponding native entry point. Counts include conditional platform entries, package metadata and helpers. They cannot be added into a remaining function count or used as a conformance percentage.

## Historical recommendations at 9b477f14c

The sections below preserve the original findings. Use the current tables above for outstanding internal and native entries.

### 1. Repair evaluator and bytecode entry points

[Core inventory](core.tsv) · Beads `rport-baesn.2`

* **23 internal names fail the final builtin check.** [internal_value_name](../eval/internal.blood#L6) lists them but delegates to [is_builtin](../eval/builtins.blood#L100). The same gate affects [compiled calls](../compiler/emit_calls.blood#L13). Start with `activeBindingFunction`, `str2lang`, `str2expression`, `strtoi`, `validUTF8`, `validEnc` and the standard connections. Map internal `bitwise*` names to the existing `bitw*` operations with the correct argument rules. The four Bessel functions need actual numerical implementations.
* **190 of the 403 missing internal routes have a same-name public entry point.** Examples include `sample`, `order`, `save`, `load` and `readBin`. For each internal, compare argument counts, promise forcing, visibility and return shape before reusing a public implementation. The [Rust registry](../../crates/r-base/src/primitives/registry/) resolves 168 of these 190 names and another 113 with no same-name Blood public route.
* **Binding inspection and stack behavior** need `getBindingType`, `getDotType`, `delayedBindingExpression`, `delayedBindingEnvironment`, `forcedBindingExpression`, `dotsExist`, `dotsLength`, `dotsNames`, `dotsElt` and the dot expression accessors. Read [promise state](../eval/session.blood) without forcing. Add `builtins`, saved error traceback, debug flags, task callbacks, `Exec` and `Tailcall`. The [Rust control handlers](../../crates/r-base/src/primitives/evaluation/control.rs) and [traceback state](../../crates/r-core/src/eval/traceback.rs) provide starting points. Preserve handler and cleanup ordering across tail transfers.
* **Source references and compiler behavior** need a shared representation. [Syntax nodes](../syntax/ast.blood) carry byte offsets. [parse_input](../eval/expressions.blood#L68) builds expressions without a parse-data table. [compiler_apply](../compiler/interface.blood#L72) matches `srcref` and checks `env` but passes just the expression on to compilation. [The emitter](../compiler/gnu_encode.blood#L158) reduces optimization levels to a boolean. Carry source spans through parsing, bytecode and errors, including `getParseData`, and honor the compiler options.

The 20 missing GNU public names group as follows.

| Area | Names |
| --- | --- |
| Evaluation and tracing | `Exec`, `Tailcall`, `browser`, `.primTrace`, `.primUntrace` |
| Method machinery | `.cache_class`, `.isMethodsDispatchOn` |
| Base values | `cumvar`, `is.single`, `enc2native`, `enc2utf8`, `unCfillPOSIXlt` |
| Session | `interactive`, `proc.time` |
| Registered routines | `.C`, `.Fortran`, `.External`, `.External2`, `.Call.graphics`, `.External.graphics` |

### 2. Complete common base and model operations

[Binding inventory](bindings.tsv) · Beads `rport-baesn.3` and `rport-baesn.4`

* [S3 dispatch](../methods/groups.blood#L11) lists seven generics missing from ordinary builtin lookup. Implement `as.data.frame`, `subset`, `transform`, `scale`, `split<-`, `anova` and `logLik`, including default methods. Reuse [data masks](../eval/scopes.blood), [frame replacement](../vectors/frame.blood) and [method forwarding](../methods/forward.blood). Preserve unevaluated column expressions for `subset` and `transform`.
* Shared R sources point to high-use dependencies. Calls to `gettextf` occur in 82 files, `sQuote` in 32, `as.data.frame` in 25, `dQuote` in eight and `sweep` in seven. Also cover `data.matrix`, `simplify2array`, `sort.int`, `str`, formula updates, contrasts, `naresid` and `napredict`.
* Fixture references suggest a useful order for statistics. `aov` appears in seven files, `D` and `StructTS` in six each, `lsfit` in four and `eigen` in three. Follow with `stl`, `poly`, `dmultinom`, `ftable`, `cmdscale` and model comparison methods. See [Rust statistics](../../crates/r-stats/src/) and [the bundled R definitions](../../crates/r-base/src/assets/rlevel/).

### 3. Make installed package code usable

[Native inventory](native.tsv) · Beads `rport-baesn.3`

[Blood's .Call handler](../eval/packages.blood#L36) recognizes three routine families, for external pointer prototypes, object size and dependency scanning. The [Rust metadata](../../crates/r-base/src/native_inventory.rs) records 292 Call, 125 External, 14 C and 14 Fortran registrations. The metadata includes routines without working Rust handlers. Of the 442 entries without Blood adapters, 105 have a literal binding reference in the sampled R sources.

Use a pure Blood registry keyed by package, interface and symbol, with arity, argument conversion and result construction. Connect it to [useDynLib registration](../packages/manifest.blood#L53), namespace lookup and the VM. Start with `C_Cdqrls`, `C_KalmanLike`, `C_ARIMA_transPars`, `C_SplineCoef` and `C_SplineEval` where Blood already has related numerical code. Keep host library loading out of the interpreter.

| Package | Bundled exports | Same name in Blood | In Blood's package catalog | No matching name |
| --- | ---: | ---: | ---: | ---: |
| stats | 465 | 328 | 39 | 137 |
| methods | 365 | 59 | 6 | 306 |
| utils | 238 | 34 | 13 | 204 |
| tools | 142 | 3 | 1 | 139 |
| grDevices | 137 | 15 | 5 | 122 |
| graphics | 88 | 35 | 10 | 53 |
| stats4 | 28 | 7 | 0 | 21 |

[Standard package lookup](../packages/registry.blood#L86) can resolve any recognized base symbol through a standard namespace, even if that package does not export it. [Export listing](../packages/attachment.blood#L129) and wildcard imports use the smaller catalog. Use package-specific export sets consistently for lookup, enumeration and imports. The [standard package list](../packages/description.blood#L9) also lacks `stats4`, `splines`, `grid` and `parallel`. Some exports are data or generated S4 metadata. For example, 153 of the methods entries begin with `.__`.

The Rust package assets use [RBG1 graphs](../../crates/r-core/src/rbg1.rs) inside files named `exports.rds` and in other package data. Blood's [lazy loader](../packages/lazy.blood#L84) expects GNU serialization and conventional database indexes. Choose a portable asset path before importing whole namespaces. Regenerating standard R streams from the pinned sources would keep Rust's private format out of the runtime. If exact reuse of the bundled graphs is required, isolate an RBG1 reader at the import boundary.

### 4. Finish partial implementations

| Area | Source evidence and remaining work |
| --- | --- |
| SEXP and ALTREP | [Compact ranges](../altrep/range.blood) and [stream decoding](../serialization/reader.blood#L292) cover selected base classes. Preserve deferred and wrapped vectors beyond decoding, add class-specific operations, and address improper pairlists, binding metadata, promise attributes and cyclic attributes. |
| Linear algebra | [Cholesky](../numeric/algebra.blood#L16) rejects pivoting. [QR](../numeric/fit.blood#L117) rejects LAPACK mode. [SVD](../numeric/spectral.blood#L98) limits vector counts. Cover `chol2inv`, eigensystems, complex data and the `La_*` internal calling conventions. |
| Optimization | [Method selection](../optimization/opt_minimize.blood#L39) excludes CG and SANN. L-BFGS-B, `nlm` and `nlminb` share a [quasi-Newton path](../optimization/search.blood#L23). Compare against the separate [Rust kernels](../../crates/r-stats/src/), including constrained steps and termination codes. |
| Models | [GLM](../numeric/glm.blood#L212) restricts prediction types and rejects prediction standard errors. [Nonlinear fitting](../optimization/opt_nls.blood#L64) restricts algorithms and subsets. [ARIMA](../timeseries/arima.blood#L34) accepts only BFGS. |
| Text and I/O | [Encoding](../vectors/encoding.blood) restricts Latin-1 and conversion targets. [Connections](../io/session.blood#L160) reject network URLs. Complete portable text, compression and connection behavior first. Specify host access separately for clocks, process calls, networking and interactive input. |
| Graphics | [Device code](../graphics/device.blood) writes SVG. Add palette and color conversion APIs, raster drawing, display lists, grid viewports and device backends. [Rust graphics engine](../../crates/r-graphics-engine/src/) and [grid sources](../../crates/r-base/src/assets/grid/) provide references. Track under `rport-baesn.5`. |

## How to read the snapshot

* **Reference versions.** Rust and Blood use the same main-branch commit above. GNU names come from [the package-pinned names.c](https://github.com/wch/r-source/blob/bac583951b728e97b9786804d3b4081f0fe18df5/src/main/names.c). The local GNU checkout at `d4cc5d9` removes `objsxp` and changes the internal arities of `RNGkind` and `set.seed`. The table includes both platform branches, counting `system` once and flagging Windows-only entries.
* **Core.** Classify distinct GNU table names by the tens digit of the evaluation field. Compare public names with literal selectors reachable from [family](../eval/builtins.blood#L45) and [is_special](../eval/control.blood#L3), including generated distribution names, function syntax and `callCC`. Compare internal names with `internal_value_name` and its callees plus direct `Recall` and `eapply` handling. Rust references point into `id_lookup.rs` and `direct_internal.rs`. Additional Rust names come from `names.rs` minus `GNU_INTERNAL_ONLY_NAMES`. Some are private helpers. The Windows internal `Sys.which` also appears as a Rust bootstrap name.
* **Bindings.** Union names from unindented function assignments in 423 [R source files](../../crates/r-base/src/assets/rlevel/) with the seven packaged export vectors. Read each gzip-compressed RBG1 string vector through its character-node references. Compare with the public selectors and `package_standard_keys`. Rows with an existing name but absent catalog entry are flagged separately. A missing same-name function may be implemented through class dispatch or supplied by guest code.
* **Usage.** Counts show distinct source files with a literal call after masking comments and quoted strings. Internal rows count `.Internal(name(...))` sites. Native rows count literal binding arguments. Fixture columns use 1,309 success and expected-error scripts in [tests/conformance](../../tests/conformance/). They indicate where to look during validation. Local definitions, conditional calls and intentional errors can inflate counts, and indirect calls can be missed. A dash indicates no matching source entry. No behavior is inferred from a name match.
