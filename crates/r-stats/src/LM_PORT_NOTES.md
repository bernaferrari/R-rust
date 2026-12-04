# Linear-model numerical fidelity notes

## Investigation result

The scalar `lm`/`lm.fit` path in the base fragments is numerically deficient
today: `lm.part16.R` forms `solve(t(x) %*% x) %*% t(x) %*% y`, and the scalar
branch of `lm.R` similarly solves `crossprod(Xk)`. Those are normal-equations
solves. Squaring the design singular values is exactly the instability GNU
avoids. The matrix-response branch of `lm.R` already uses `qr()`/`qr.coef()`.

GNU does **not** use the normal equations. `stats::lm.fit` calls
`.Call(C_Cdqrls, x, y, tol, FALSE)` with default `tol = 1e-7`; `Cdqrls` calls
the LINPACK-derived Fortran `dqrls`, which is `dqrdc2` plus `dqrsl(job=1110)`.
This is LINPACK's limited deficiency pivoting, not LAPACK's max-norm GEQP3:
columns whose reduced norm falls below `tol` times their original norm are
rotated to the right edge, while otherwise the incoming column order is kept.
Rank is `min(k - 1, n)` after that rotation. GNU then NA-pads the unused
coefficient rows in pivot order and inverse-permutes them with
`coef[pivot] <- coef`; `fitted.values` is `y - residuals`, not an independent
`x %*% beta` multiplication.

rport already had the oracle-matched LINPACK pieces in `qr.rs` behind
`.qr_factor`/`.qr_apply` (`dqrdc2_impl`, scalar reflector application, and the
triangular backsolve). `r-math` has no dqrls/dqrdc2 implementation; the small
`r-base/src/lapack` module is LU/condition-number machinery, not dqrls.

## What this crate now provides

`lm.rs` adds:

* `dqrls` — a raw GNU `dqrls`/`Cdqrls` kernel for column-major inputs. It
  returns the packed QR, pivot-order coefficients, residuals, `Q'Y` effects,
  rank, pivot, qraux, and pivoted flag. Multiple right-hand sides use the
  column-major `p × ny`/`n × ny` layout.
* `lm_fit_core` — GNU `lm.fit`'s numerical assembly over that kernel: rank
  checking for `singular.ok`, NA-padding in pivot order, inverse pivoting,
  `y - residuals` fitted values, effects, packed QR, rank, and residual df.
* `cdqrls_primitive` — primitive-ready GNU `Cdqrls(x, y, tol, chk)` result
  assembly. It is deliberately not registered here because primitive IDs and
  `primitives.rs` are owned outside `r-stats`.

The implementation reuses the existing scalar QR loops without arithmetic
reassociation. Oracle tests cover Longley, mixed `1e8`/`1e-8` column scales,
rank deficiency with nontrivial pivot rotation, Hilbert rank reduction, exact
collinearity, and multiple right-hand sides. Coefficients, fitted values,
residuals, and effects are compared bit-for-bit against the pinned GNU
R-devel oracle. Oracle probes transfer inputs as C99 hexfloats rather than
decimal spellings: R's decimal reader is not always correctly rounded for
17-digit decimals, so decimal-only transfer can probe a neighboring input.

## Foreign wiring follow-up (outside `r-stats`)

The runtime will not change until a foreign owner rewires the fragments. Two
viable paths exist.

### Minimal fragment-only path (already-available primitives)

`qr()`, `qr.coef()`, `qr.resid()`, and `qr.qty()` are already registered and
match GNU bit-for-bit for the probe matrix. A fragment owner can replace the
normal-equations body of `lm.fit` with this arrangement:

```r
qz <- qr(x, tol = tol)
if (!singular.ok && qz$rank < ncol(x)) stop("singular fit encountered")
coef <- qr.coef(qz, y)       # already inverse-pivoted and NA-padded
res  <- qr.resid(qz, y)      # dqrsl's rsd lattice
eff  <- qr.qty(qz, y)        # GNU's effects
fv   <- y - res              # not qr.fitted(): GNU uses this subtraction
if (!is.null(offset)) fv <- fv + offset
qrout <- list(qr = qz$qr, qraux = qz$qraux, pivot = qz$pivot,
              tol = tol, rank = qz$rank)
class(qrout) <- "qr"
```

Then assemble GNU's result order:

```r
list(coefficients = coef, residuals = res, effects = eff, rank = qz$rank,
     fitted.values = fv, assign = attr(x, "assign"), qr = qrout,
     df.residual = nrow(x) - qz$rank)
```

The wrapper still owns GNU's surrounding checks and names: zero-row/zero-column
admission, `offset`, `method` warning, `chkDots`, `dn <- colnames(x) %||%
paste0("x", 1:p)`, coefficient names/dimnames, and effects names
`c(dn[pivot[seq_len(rank)]], rep.int("", n-rank))`. Do not use `qr.fitted()` as
`fitted.values`; it computes the projection xb independently and can differ
from GNU in the final bit even though it is itself correct.

The scalar branch of `lm.R` must consume this fit rather than solving
`crossprod(Xk)`: remove the sequential `solve(crossprod(...))` keep-scan and
let dqrdc2 pivot/rank determine aliasing. This preserves the simple exact-
collinearity contract `coefficients == c(0, 1, NA)` (up to GNU's signed-zero
bit) while making near-collinearity accurate. `lm.wfit` is the same wrapper
after row-scaling `x` and `y` by `sqrt(w)`; its zero-weight reconstruction and
unscaling remain R-level semantics.

A prototype of this fragment-only arrangement was run without editing foreign
files. On Longley, mixed-scale, rank-deficient, and Hilbert-8 probes it matched
GNU R 4.6.2 at `format(..., digits = 15)` for coefficients, fitted values,
residuals, RSS, rank, and df.

### Native primitive path (uses `cdqrls_primitive`)

If the owner prefers GNU's native shape, register `r_stats::lm::cdqrls_primitive`:

1. Add a new `CDQRLS` primitive id in `crates/r-core/src/primitive_ids.rs`
   (next free id at the time of wiring), and import it in
   `crates/r-base/src/primitives.rs`.
2. Add `.cdqrls` (or the chosen internal spelling) to the primitive-name list
   and `primitive_id_for_name` table.
3. Add dispatch arm(s) beside `QR_FACTOR`/`QR_APPLY`:
   `CDQRLS => r_stats::lm::cdqrls_primitive(heap, interner, args, caller_env)`.
   `primitives.rs` currently has both the narrow delegated dispatcher and the
   cold dispatcher; the arm belongs anywhere `QR_FACTOR` is handled.
4. Rewrite `lm.part16.R` as GNU's wrapper around `.cdqrls(x, y, tol, FALSE)`,
   preserving the exact `lm.fit` source semantics cited above.

The fragment-only path is smaller and sufficient numerically because the QR
primitives already expose the same dqrdc2/dqrsl arithmetic. The native path is
closer to GNU's call structure and avoids repeated R-level composition.
