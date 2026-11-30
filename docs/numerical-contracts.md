# Numerical Contracts for the FMA-Affected Kernels

This document records the two-mode comparison doctrine and the per-operation
numerical contracts for every kernel in the tree that contains deliberate
fused multiply-add (FMA) contraction sites. It is the written counterpart of
the portable property tests in `crates/r-runtime/tests/numerical_contracts.rs`,
which are the executable acceptance criteria for the **portable** mode.

## The two modes

1. **Portable numerical compatibility — the default product contract.**
   Any conforming build of rport (fused or unfused scalar arithmetic, any
   platform, any libm within the port's platform matrix) must satisfy the
   *numerical properties* of each operation: monotonicity, d/p/q identities,
   tail behavior, residual orthogonality, convergence status, and parameter
   estimates within operation-specific statistical tolerance. Acceptance is
   expressed as property bounds calibrated to pass under 1-ulp input
   differences but tight enough to catch real defects (wrong branch, lost
   rank, non-convergence, sign errors). These bounds live in
   `crates/r-runtime/tests/numerical_contracts.rs` and must hold in `--release`
   on every supported target.

2. **Exact-build reproduction — pinned-oracle evidence, narrower.**
   For some kernels we additionally contract to reproduce the *exact*
   rounding path of the pinned GNU R build
   (`r-source/` at GNU 4.7.0-dev, oracle `Rscript` at
   `~/.cache/rport/r-oracle/bac5839…/`): identical iterates, identical
   evaluation counts, bit-identical printed output. This is evidence about a
   specific compiler/flags pairing (clang/arm64 `-O2` with default
   `-ffp-contract=fast`, gfortran for the Fortran kernels), not a promise
   that holds across platforms. It is enforced by the exact-oracle
   conformance corpus (the strict conformance corpus, `scripts/conformance_parity.sh`)
   and by in-module golden tests (e.g. the rbeta Marsaglia-MultiCarry stream
   test in `crates/r-math/src/dist/beta.rs` at 1e-13 relative tolerance, and
   the vmmin Rosenbrock count test in `the R-level `optim(method = "BFGS")` surface`
   asserting `(99, 44, 0)` fn/grad counts).

The rule of thumb: **FMA contraction is part of the exact-build contract
only where the pinned oracle's rounding path is observable** (iteration
counts, bit-exact cancellation, RNG streams). It is *never* part of the
portable contract; the portable tests must pass with contraction removed.

## Per-operation contracts

| Kernel | Intended algorithm | FMA in contract? | Portable acceptance criterion | Exact-build evidence |
|---|---|---|---|---|
| `vmmin` / BFGS through the R-level `optim(method = "BFGS")` surface | Nash's compact variable-metric BFGS with cubic-free line search (ACCTOL acceptance, gradient projection restarts) | Yes for exact-build: the oracle's contracted line-search rounding changes the Rosenbrock path (120 vs 118 fn evals); the checked-in GNU count contract pins it (commit `1970dfda`, de-fuse in `43208ded` reverted). No for portable. | Convergence code `fail==0`; objective strictly decreases from start; returned point within 1e-4 of the analytic Rosenbrock optimum `(1,1)` with `fmin < 1e-10`; independently computed gradient 2-norm `< 1e-3` at the result; exact quadratic recovered to 1e-8; `maxit=0` short-circuit returns the starting value. See `bfgs_*` tests. | In-module Rosenbrock count test (99 fn / 44 grad evals, captured from GNU vmmin with identical callbacks, reltol 1e-8); `arima0_public_contract` fixture; arima/StructTS/ts_smooth/loglin conformance set 103/103 (commit message of `1970dfda`). |
| `lbeta` tails (`crates/r-math/src/special/lbeta.rs`) | lgamma with `lgammacor` correction; asymptotic branches for large p/q | Yes for exact-build on the asymptotic branches: the clang/arm64 build contracts each `a*b+c`; mirrored with explicit `fma` so large-argument results match bit-for-bit. No for portable. | Log-beta consistency: `lbeta(a,b) == lbeta(b,a)`; `dbeta` integrates to 1; d/p/q round-trips (below) hold with tolerances that absorb a 1-ulp lbeta change. | `98cb1b73` introduced the contraction ("lbeta FMA contraction") with the qbeta.c exact-port wave; corpus `d-p-q-r-tests` / `d-p-q-r-tst-2` drivers pass strict. |
| `qbeta` tails (`crates/r-math/src/dist/beta.rs`, exact port of `qbeta.c` incl. `DBL_MIN_EXP` control flow and MaybeSwap) | AS 109/Brackets + Newton refinement on the logit scale, switching on `DBL_MIN_EXP` scaling near the boundary | The tail refinements inherit lbeta's contracted values, so contraction matters for exact-build only; the portable contract is tail *behavior*, not bits. | Tail monotonicity in p for both tails (grids to p = 1e-12 and 1-1e-12); round-trip `pbeta(qbeta(p)) ≈ p` with tolerance derived from conditioning (`1e-12 + q·dbeta(q)·1e-9`); `log.p` entry agrees with plain entry to 1e-9 relative; closed-form references `Beta(1,1)≡p`, `Beta(a,1)=p^(1/a)`, `Beta(1,b)=1-(1-p)^(1/b)`, symmetric median ≡ 0.5; endpoints p=0/1 → 0/1; shape extremes to 1e10 stay finite and inside the support; out-of-range p → NaN; `dbeta` is the central-difference derivative of `pbeta`. See `qbeta_*` / `dbeta_*` tests. | Corpus cases `108_qbeta_numeric`, `517_qbeta_pbeta_roundtrip` (strict goldens); `demos2/p-qbeta` last-ulp codegen residual documented as platform-dependent in `98cb1b73`. |
| `ddot` / `daxpy` in LINPACK QR (`crates/r-stats/src/qr.rs` and `crates/r-stats/src/linpack.rs`) | Reference BLAS semantics; LINPACK `dqrdc2`/`dqrsl` pivoted Householder least squares as used by `lm`/`Cdqrls` | Yes for exact-build: GNU builds the reference BLAS with `-ffp-contract=fast`; identical inputs (e.g. a model-matrix column in both x and y) must cancel *exactly*, which requires the fused `dy += da*dx`. No for portable. | Rank recovery on known-rank designs (full rank → k=3; exact collinearity → k=2 at tol 1e-7); residual orthogonality `|x_j' r| ≤ 1e-10·‖x_j‖·‖r‖·n` for every column; fitted+residual reproduces y to 1e-12 relative; coefficients of an exact system recovered to 1e-10 with machine-level residual (`‖r‖ ≤ 1e-12‖y‖`); noisy-design coefficients within 0.15 of truth. See `lm_qr_*` tests. | Introduced in `43208ded` ("dummy.coef via contracted ddot/daxpy") as part of closing the 91 conformance failures; `lm-tests` driver passed strict at the cited historical checkpoint. |
| `uncmin` / `nlm` sites (`crates/r-stats/src/nlm.rs`: ddot/dnrm2 accumulators, Householder `dsteps`, line-search `xpls = lambda·p + x`) | Gay's UNCMIN optif9 as wrapped by GNU `nlm` | Yes for exact-build at the listed sites: gfortran -O2 (Rblas) contracts each accumulate; the `xpls` update is the clang contraction that makes iterates bit-exact whenever lambda is not a power of two. One documented residual: a final un-replicated contraction leaves ~1e-8 relative drift in terminal nlm values (identical at R display precision; code and iteration count exact — see in-module `nlm_rosenbrock_matches_gnu`). No for portable. | Portable convergence properties follow the same shape as the vmmin contract (failure code, decrease, gradient norm at result, optimum within statistical tolerance); exercised end-to-end by the `nlm` conformance cases (`655_nlm`, `656_nlminb` PORT neighbor). | Commit `98cb1b73` ("uncmin optif9 engine fixed and FMA-aligned to the oracle build"); in-module `nlm_rosenbrock_matches_gnu` golden with the ~1e-8 residual documented. |
| `nls` port-algorithm trace + `TukeyHSD` bounds (reg-tests-1b.R, the R-level nls path and `crates/r-math/src/dist/tukey.rs`) | GNU `nls(.., algorithm="port", trace=TRUE)` iterates via `nlminb`; TukeyHSD confidence bounds via `qtukey` | **No — classified platform-dependent; digits are NOT fused.** | Iteration count and convergence code identical to the oracle; fitted parameters within 1e-5 relative; RSS agrees at displayed precision; TukeyHSD bounds within 1 ulp of displayed digits. | reg-tests-1b.R diff (2026-10-13, oracle r90451, report `/tmp/up-report-1brev-fresh2`): nls trace last-digit drift (`78907.68 (2.04e+00): par = (-0.02991565 93.57375 171.0867)` vs `-0.02991561 93.57374 171.0866`; tolerance `1.178e-06` vs `1.165e-06`), same iteration count (7) and RSS `13187`/`1319`; TukeyHSD warpbreaks `lwr` `6.642382` vs `6.642383`. |
| Compressed temp-file sizes in reg-tests-1b.R save/read.table blocks (`file.info(tf)$size` for `gzfile`/`bzfile`/`xzfile` writers) | Deflate/bzip2/xz encoders backing rport's connections | **No — platform-dependent by nature** (encoder version/level choices change byte counts, not contents). | Round-trip readback identical to what was written; decompressed contents byte-identical to the oracle's. | reg-tests-1b.R diff (2026-10-13): `582`/`482` identical, xz-family `476` (oracle) vs `2176` (rport) — readback `stopifnot(identical(read.table(tf), morley))` passes in both engines. |

### LOESS edge contracts (families: metadata, tracing, degeneracy, memory, cancellation)

Oracle-verified 2026-10-16 against `r90451` with differential probes
(`/tmp` scratch, reproduced by the checked-in regressions below):

1. **Call/terms metadata** — byte-match. `loess(y~x, data=…)` stores the
   call and `terms` exactly as GNU: deparsed call, `term.labels`
   (incl. `poly(x, 2)`), `predvars`/`dataClasses`, `model.frame()` column
   order with the `(weights)` name, `update(fit, …)` and
   `predict(fit, newdata=…)`. Regression:
   `loess_call_terms_and_degenerate_contracts_match_gnu`
   (`crates/r-runtime/tests` LOESS fixtures).
2. **Iteration tracing** — byte-match. `print.loess` headers for
   `family="symmetric"` (Residual Scale Estimate) vs gaussian (Residual
   Standard Error), under `surface="direct"/"interpolate"` ×
   `trace.hat="exact"/"approximate"`, agree with the oracle to all printed
   digits (robust iteration arithmetic already covered by pinned fixtures).
3. **Singular/degenerate fixtures** — GNU *warns and continues*; rport now
   reproduces the whole `ehg127` diagnostic stream (`span too small…`,
   `at`/`radius`/`all data on boundary…`, `pseudoinverse used at`,
   `neighborhood radius`, `reciprocal condition number`,
   `There are other near singularities as well.`, `zero-width
   neighborhood…`) with GNU's `%.5g` formatting, emission order and
   cumulative `sing`/`rcond` state, and the flush semantics for outcomes:
   zero-width (0/0) neighborhoods yield zero coefficients, all-zero-weight
   underdetermined (`k > nf-1`) neighborhoods yield NaN, zero traces pin
   `ehg141`'s `z` clamp so `enp = n - delta1` (e.g. zero weights →
   `enp = 0, s = 0`; `loess(rep(3,5)~rep(1,5), degree=0)` → `s = 3`), and
   `p > n` still errors with `invalid 'x'`. Regressions:
   `loess_call_terms_and_degenerate_contracts_match_gnu`,
   `loess_singular_neighborhood_warnings_match_gnu`.
   Classified **platform-dependent residuals** (rounding debris of LINPACK
   `dqrdc`/`dsvdc` on rank-deficient designs, which rport's Jacobi SVD does
   not reproduce): (a) the printed `reciprocal condition number` digits on
   *near*-singular but non-degenerate neighborhoods (oracle `1.1553e-16`,
   rport `5.4160e-24` — both flag the same singularity); (b) on
   all-identical predictors the oracle's k-d tree contains a zero-width
   vertex rport's tree does not, so the trailing `zero-width neighborhood`
   warning can be absent; (c) which fitted entries are NaN on
   heavy-duplicate degree-2 fits can differ at one boundary point, and
   `enp`/`trace.hat` differ by ≤ 2e-4 relative on rank-deficient
   neighborhoods (e.g. oracle `5.93360844394144` vs rport
   `5.93256659639691`).
4. **Dense influence-matrix memory budget** — **intentional divergence**
   (bead `rport-aa96`): before any dense allocation, `loess_workspace_bytes`
   admits a conservative estimate of `8·(n·(4n + 2·queries +
   vertices·(d+1) + 256) + 16·queries)` bytes (vertices = 0 for direct
   surfaces) against a 256 MiB per-operation ceiling; beyond it
   the fit/predict errors with `LOESS workspace limit exceeded (256 MiB);
   reduce observations or prediction rows` and the session stays usable.
   For `surface="direct"` fits (queries = n) this rejects `n ≥ 2344` where
   GNU R would happily allocate the `n×n` influence matrix until process
   limits. Regression: `loess_workspace_error_preserves_the_session`.
5. **Cancellation during numerical loops** — cooperative contract: the
   owned kernel polls the session's cancellation token at checkpoints in
   fitting, interpolation, prediction and exact diagnostics; an interrupt
   unwinds with a recoverable `operation cancelled` error and a live
   session. Regression:
   `loess_can_be_cancelled_without_poisoning_the_session`.

## Reference matrix

The external review asked for a four-row reference matrix. Status against
what exists in the repo's harness history (the `/tmp` scratch harnesses are
gone; the surviving evidence is in the checked-in tests, fixtures, CHANGELOG
entries and commit messages cited above):

| Reference row | Exists? | Where / what would need building |
|---|---|---|
| **Pinned GNU executable** (oracle `Rscript`, same fixtures) | **Exists.** | `scripts/conformance_parity.sh` runs both engines against goldens — the strict conformance corpus (CHANGELOG, 2026-10-11 wave). Oracle pinned by `scripts/install_r_oracle.sh` / `validate_r_oracle.py`. |
| **Same GNU source, contraction disabled** (`-ffp-contract=off`) | **Not built.** | The portable tests in `crates/r-runtime/tests/numerical_contracts.rs` are the standing surrogate: they are written to pass with contraction removed, so any conforming unfused build satisfies the portable contract. Building the actual unfused oracle (clang `-ffp-contract=off` recompile of `r-source/nmath` + `appl`) would turn rows 1–2 into a direct A/B; no such artifact is checked in. |
| **Another build of GNU R** (different compiler/platform) | **Partially.** | The rbeta golden test cites stock homebrew R 4.6.1 (clang default contraction) as a second binary at 1e-13 relative tolerance; `98cb1b73` classifies BLAS/LAPACK sessionInfo lines and the demos2/p-qbeta last-ulp codegen residual as platform-dependent in the comparison policy. No systematic cross-build harness exists. |
| **Independent high-precision / invariant check** | **Exists (invariants), partial (high precision).** | Invariant checks are now the portable test file (round-trips, monotonicity, orthogonality, closed-form references). Historical invariant evidence: `517_qbeta_pbeta_roundtrip` conformance case, `627_optim` Rosenbrock case. An arbitrary-precision (e.g. MPFR/Rational) cross-check of qbeta tails is not present and would need building. |

## Running the acceptance tests

```sh
scripts/cargo_dev.sh test -p r-runtime --release --test numerical_contracts
```

The exact-oracle corpus (which these tests deliberately do not duplicate)
remains the gate for mode 2:

```sh
./scripts/conformance_parity.sh --check
```
