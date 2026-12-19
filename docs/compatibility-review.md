# Rport compatibility review

The browser, desktop, and mobile builds run real R code locally without a C or
Fortran runtime. Keep the release label experimental: strong conformance on the
standard library and language core does not imply compatibility with arbitrary
compiled CRAN packages, native host sockets, or untrusted code.

## Current measured scope (`73f3a97c9`, 2026-12-19)

Measured on x86_64 Linux in [CI #50457328070](https://github.com/bernaferrari/R-rust/actions/runs/50457328070)
against the pinned GNU R 4.7.0 r90451 oracle
(`bac583951b728e97b9786804d3b4081f0fe18df5`, `RPORT_REQUIRE_PINNED_ORACLE=1`),
with release WebAssembly (`wasm32-unknown-unknown`) verified for `r-wasm`:

| Verification suite | Result | Notes |
| --- | --- | --- |
| Exact-oracle conformance (`scripts/conformance_parity.sh --strict`) | **1,309 / 1,309 (100%)** | `0` failed, `0` xfail, `0` skipped |
| Curated upstream slices (`--suite curated --strict`) | **15 / 15 (100%)** | All 15 byte-exact against pinned GNU R |
| Whole-script diff parity (`scripts/script_diff_parity.sh --check`) | **10 / 10 (100%)** | Byte-exact |
| Whole upstream GNU R `tests/*.R` (`70` tracked drivers) | **35 pass, 16 xfail, 19 skip** | **51 / 51** runnable exit `0`; **35** byte-exact under `--strict` (incl. `utf8-regex.R`, `reg-plot.R`, `reg-IO.R`, `reg-IO2.R`, `reg-S4.R`, `reg-encodings.R`, `lm-tests.R`, `arith.R`, `complex.R`, `conditions.R`, `eval-etc.R`, `print-tests.R`, `r-strict-tst.R`); **16** `xfail` (`classes-methods.R`, `d-p-q-r-tests.R`, `datetime2.R`..`datetime4.R`, `demos.R`, `iconv.R`, `lapack.R`, `PCRE.R`, `reg-BLAS.R`, `reg-S4-examples.R`, `reg-tests-1a.R`..`1d.R`, `reg-tests-2.R`) exit `0` with only pointer/timing/locale/tz/OpenMP/`.libPaths`/SVD-sign/BTPE/gc diffs tracked in [`tests/upstream-r/dispositions.tsv`](../tests/upstream-r/dispositions.tsv) (verified through [CI #50525816837](https://github.com/bernaferrari/R-rust/actions/runs/50525816837)) |
| Combined pinned upstream union (`15` curated + `70` whole) | **50 pass, 16 xfail, 19 skip** | `0` unexpected failures (`strict_pass: true`, `full_inventory_complete: true`) |
| Additional skipped upstream drivers exiting `0` | **1 / 19** (`52 / 70` total exit `0`) | `reg-translation.R` (`PCRE.R`, `lapack.R`, `reg-S4-examples.R`, and `reg-tests-2.R` were promoted from `skip` to `xfail`) |
| Out-of-scope host/Windows/network/CRAN skips | **11 / 19** | `reg-win.R`, `internet.R`, `internet2.R`, `download.file.R`, `libcurl.R`, `sockets.R`, `test-system.R`, `CRANtools.R`, `reg-packages.R`, `isas-tests.Rin`, `no-segfault.Rin` (`52 / 59 = 88.1%` of in-scope upstream drivers execute cleanly to exit `0`) |
| GNU R v12 bytecode VM (`compiler` + `bcEval`) | **129 / 129 opcodes (100%)** | Full lowering and bytecode execution in pure Rust |

### Standard R package exported-symbol census (`9fcb6b6c6`)

Measured directly via `ls("package:<pkg>", all.names = TRUE)` comparing
`target/release/r-host-cli` against pinned GNU R 4.7.0 `Rscript --vanilla`:

| Package | GNU R 4.7.0 | Present in Rport | Coverage | Status |
| --- | ---: | ---: | ---: | --- |
| `stats` | 465 | 465 | **100.0%** | Complete export surface |
| `methods` | 365 | 365 | **100.0%** | Complete export surface |
| `grid` | 249 | 249 | **100.0%** | Complete export surface (viewports, layouts, units + `Ops.unit`, vector drawing, compositing groups/masks/gradients/patterns/paths/glyphs, xspline/bezier, transforms, grob trees) |
| `utils` | 238 | 238 | **100.0%** | Complete export surface |
| `tools` | 142 | 142 | **100.0%** | Complete export surface |
| `grDevices` | 137 | 137 | **100.0%** | Complete export surface |
| `datasets` | 108 | 108 | **100.0%** | Complete dataset surface |
| `graphics` | 88 | 88 | **100.0%** | Complete export surface |
| `parallel` | 38 | 38 | **100.0%** | Complete Wasm-portable export surface (sequential single-worker execution + L'Ecuyer-CMRG streams) |
| `stats4` | 28 | 28 | **100.0%** | Complete export surface |
| `splines` | 13 | 13 | **100.0%** | Complete export surface |
| `compiler` | 9 | 9 | **100.0%** | Complete export surface |
| `base` | 1,415 | 1,401 | **99.0%** | Only 14 host-only C-DLL/socket/FIFO/curl/zstd bindings omitted (`dyn.load`, `dyn.unload`, `library.dynam`, `library.dynam.unload`, `getCallingDLL`, `getCallingDLLe`, `socketConnection`, `serverSocket`, `socketAccept`, `socketSelect`, `socketTimeout`, `fifo`, `curlGetHeaders`, `zstdfile`) |
| **Default 7 packages** (`base`..`methods`) | **2,816** | **2,802** | **99.5%** | |
| **All 13 standard packages** | **3,295** | **3,281** | **99.6%** | **12 / 13 packages at 100%** |

Presence of an export does not by itself prove identical behavior on every
edge case; behavioral parity is established by the conformance and upstream
suites above.

## Historical baseline & area notes

An earlier [Linux checkpoint](https://github.com/bernaferrari/R-rust/actions/runs/48975172990)
at `6024fc0e9ca86fab5c00b92d53df7c64e8bec1cb` passed 15/15 curated controls and
29/70 whole upstream scripts (11 differing, 30 skipped). Adding curated and
whole-file counts would double count evidence; keep each suite reported separately.

| Area | Evidence and limit |
| --- | --- |
| Evaluator, bytecode, and packages | Full GNU R v12 bytecode lowering and all 129 `bcEval` opcodes are implemented. `reg-S4.R`, `reg-tests-3.R`, and `reg-examples3.R` pass byte-exact; `classes-methods.R`, `demos.R`, `reg-tests-1a.R`..`1d.R`, and `reg-tests-2.R` run to exit `0` with only pointer/base-count/clock/library-path/SVD-sign or remaining `stats4`/S3-call-attribution diffs. |
| Statistics and host behavior | `utf8.R`, `utf8-regex.R`, `reg-plot.R`, and `reg-plot-latin1.R` pass byte-exact under `--strict`; `d-p-q-r-tests.R`, `datetime2.R`..`datetime4.R`, `iconv.R`, and `reg-BLAS.R` exit `0` as documented `xfail`s in `tests/upstream-r/dispositions.tsv` (timing, internal vs glibc tz/iconv strings, OpenMP SIMD warning). |
| Random numbers | [The default generator](../tests/conformance/cases/534_mersenne_twister_default_stream.R) and [generator changes](../tests/conformance/cases/1223_random_kinds.R) have distinct probes. The latter exercises seven uniform generators, five normal generators, state restoration and sampled draws. These checks do not prove every distribution or every input. |
| Native extensions | [The resolver inventory](gnu-r-api-inventory.md) records package, interface and arity. A resolved registration says nothing about the effects of calling it. Require a behavioral probe for each advertised workflow. Arbitrary shared libraries from CRAN cannot be loaded into the browser build. |
| Browser | [Worker tests](../website/tests/runtime-memory-regex.spec.ts) exercise actual Wasm, resource refusal and session recovery. Run those tests on the built site as well as the development server for any advertised release path. Native filesystem and process behavior do not carry over to the browser. |
| Android | Verify the generated Kotlin interface against the Rust source, package the real JNI library, and exercise recovery across activity recreation. An emulator can check focus, button labels and keyboard input. Spoken announcements and usability still require assistive technology testing. |
| Memory and safety | The [safe API audit](safe-api-audit.md) covers the public interface. Keep runtime quotas, cancellation and isolation separate. A session can reject an oversized result without accounting for every allocation in the renderer or regex engine. Do not treat an embedded session as a sandbox for untrusted programs. |

For a release, publish the commit, target, artifact hashes and observed
outcomes together. Preserve skipped and differing scripts in the report. The
[upstream dispositions](../tests/upstream-r/dispositions.tsv) describe what
the project intends to support. A release decision needs the actual results
from that revision.
