# Performance and memory

<a id="rove-and-webr-in-chromium"></a>

## R.rs and webR in Chromium

To compare the Wasm builds, run these commands from the repository root.
The benchmark installs [webR 0.6.1](https://www.npmjs.com/package/webr/v/0.6.1)
under `target/` so it stays out of the website bundle. This pins the comparison
independently of the [Kotlin workbench](../apps/workbench/README.md#browser-workbench).

```sh
npm install --prefix target/bench-webr --ignore-scripts --no-save webr@0.6.1
cd website
pnpm install --frozen-lockfile
pnpm exec playwright install chromium
pnpm build:runtime
pnpm bench:webr --extended --models --workloads
```

The default browser build uses the speed-optimized profile labeled **Slim**
in the historical tables and CSV files. **Full** is now **R.rs Extended**.
To include it, run `pnpm build:runtime:extended` and add `--compare-extended`
to the benchmark command. Both release builds default to optimization level 2.

Run `pnpm bench:webr` for the five core timings. Add `--models` for five more
[linear models](#linear-models), `--extended` for ten numerical tests,
`--workloads` for 37 [everyday operations](#everyday-workloads),
`--data` for 15 [data analysis cases](#data-analysis) or `--vectors` for
11 [vector and matrix operations](#vector-and-matrix-operations).
Use `--sizes` to recompress the binaries and reproduce the size comparison.
See the [build requirements](../website/README.md#checks-and-production-build).

### What ran

The [benchmark](../website/scripts/benchmark-webr.mjs) ran locally on an Apple
M2 Max with Chromium 161.0.8219.4, Node 24.22.3 and the R.rs runtime at
`755891734`. Each engine used a separate worker. All three loaded local
assets, initialized their sessions and created the same inputs before timing.

| R expression | Full (ms) | Slim (ms) | webR (ms) |
| --- | ---: | ---: | ---: |
| `x * x + 2 * x + 1` | 0.43 | 0.41 | 0.45 |
| `coef(lm(response ~ predictor))` | 0.86 | 0.82 | 1.20 |
| `A %*% B` | 1.43 | 1.40 | 2.75 |
| `crossprod(A)` | 0.73 | 0.73 | 2.25 |
| `solve(S, b)` | 1.10 | 1.03 | 1.25 |

The vector has 100,000 doubles. The linear fit uses 1,000 observations
and one predictor. Both matrices are 192 × 192 doubles. The solve uses
`S <- crossprod(A) + diag(192)` and a single right-hand side.

Each run uses three warmup batches followed by nine measured batches.
For each operation, we took the median of the nine batch timings, then
the median across three runs. The order rotates each round. Each batch runs the R
expression 1–12 times and returns one checksum. Timing includes parsing,
evaluation, the checksum and one worker round trip per batch. The harness
compares sums after every batch. It also checks final lengths, sums of squares
and position-weighted sums. It compares all values for results with up to 128
entries and 128 evenly spaced values for longer results. If any check fails,
the script reports the error, skips that timing and exits with a failure status
after the remaining comparisons.
It accepts differences up to `1e-8 * max(1, abs(reference))`. Matching summaries
are a sanity check. See [conformance](conformance.md) for numerical tests.

### Linear models

Run `pnpm bench:webr --models` for the first six `coef(lm(...))` calls
on 1,000 observations. Add `--workloads` for the row subset. Times are
milliseconds per fit. The earlier results are from `8ba66f0ff` with slim
at `s`. The data frame and factor are created before timing. Each call
constructs a fresh model.

| Predictors or options | Previous full | Full | Previous slim | Slim | webR |
| --- | ---: | ---: | ---: | ---: | ---: |
| One numeric predictor | 0.98 | 0.86 | 1.12 | 0.82 | 1.20 |
| Same predictor from a data frame | 0.82 | 0.66 | 0.98 | 0.66 | 1.08 |
| Three numeric predictors | 0.88 | 0.70 | 0.98 | 0.68 | 1.34 |
| Factor and numeric predictor | 1.40 | 1.13 | 1.63 | 1.10 | 1.73 |
| Log-transformed predictor | 0.88 | 0.68 | 1.00 | 0.68 | 1.10 |
| One predictor with weights | 1.00 | 0.82 | 1.15 | 0.77 | 1.18 |
| Subset where predictor > 0 | 1.10 | 0.90 | 1.25 | 0.90 | 1.25 |

R.rs now builds additive terms, numeric columns and ordinary treatment
contrasts in Rust. R still evaluates transformations and custom methods on each
call. The [regression tests](../crates/r-base/tests/fixtures/lm-additive.R)
check reference levels, contrasts, transformed variables, weights, offsets,
missing rows, row names on predictions and changes to the input between fits.
Subset fits keep explicit row labels. Predictions can use the same design
matrix code when the formula has no response.

### Extended comparison

Times are milliseconds per call. The first column of timings uses the full
build at `1f973026c`. The other three use the same versions as the [core timings](#what-ran).

| Operation | Previous full | Full | Slim | webR |
| --- | ---: | ---: | ---: | ---: |
| `unique(x)` | 1664.00 | 1.10 | 1.10 | 2.90 |
| `order(x)` | 45.20 | 2.07 | 2.10 | 2.47 |
| `sort(x)` | 45.33 | 2.43 | 2.40 | 3.53 |
| `quantile(x)` | 45.90 | 2.27 | 2.23 | 2.50 |
| `lm.fit(X, response)` coefficients | 0.38 | 0.18 | 0.18 | 0.22 |
| `qr(U)` factors | 3.50 | 0.40 | 0.37 | 0.50 |
| `dist(U)` | 96.10 | 5.30 | 5.20 | 17.90 |
| `solve(S, b, tol = 0)` | 1.77 | 0.88 | 0.85 | 1.07 |
| Symmetric eigenvalues of `S` | 62.10 | 3.00 | 2.90 | 3.20 |
| `loess(response ~ predictor)` fitted values | 648.90 | 6.10 | 6.00 | 8.10 |

The vector contains 100,000 values with repeated keys. `unique()` now uses a
position index that also serves `match()`, `duplicated()` and integer
groups in `rowsum()`. Numeric ordering counts all radix buckets in one scan.
Euclidean distances on finite data accumulate by column in the original
coordinate order. The default interpolated LOESS fit computes leverages
without building the full 1,000 × 1,000 hat matrix. Exact statistics still
use that matrix.

The [LOESS kernel](../crates/r-stats/src/loessf.rs) now restores the QR
reflectors once per local fit. For each weighted unit response the first
dot product usually has just one nonzero term. The last reflector only
needs to update the entry used in the fit. One-dimensional interpolation
reads the two endpoints directly. The [LU factorization](../crates/r-base/src/lapack/real.rs)
and [symmetric reduction](../crates/r-stats/src/eigen/symmetric.rs) process
adjacent columns together while preserving each sum’s original order.

`X` contains the intercept and predictor from the `lm()` example. Passing it
to `lm.fit()` skips formula processing and model construction. `U` has 1,000
rows and 16 columns. Setting `tol = 0` isolates the cost of solving without
the reciprocal condition check. The default `solve()` keeps that check.

### Everyday workloads

[Download all 57 comparisons](webr-benchmarks.csv) with each of the three runs
and the medians in milliseconds. Each operation counts once. We classify the published
medians rounded to 0.01 ms. The middle
column groups timings within 5% of webR to make small differences easier to
spot. This threshold is descriptive. No significance test was performed.

| Across 57 operations | Faster than webR | Within 5% | Slower than webR |
| --- | ---: | ---: | ---: |
| Full | 54 | 3 | 0 |
| Slim (`2`) | 55 | 2 | 0 |

Results can cross the 5% threshold as batch length and timer resolution change,
especially for sub-millisecond calls. The 57-case suite uses three
predictions per batch. See the CSV for individual runs.

The [previous comparison](https://github.com/bernaferrari/R-rust/blob/19a7815a026a85144b042a0bef058fe562c3584a/docs/webr-benchmarks.csv)
found seven operations more than 5% slower in full R.rs. Both builds now
lead by more than 5% on all seven in the main suite. Times are in
milliseconds per call.

| Operation | Previous full | Full | Slim | webR |
| --- | ---: | ---: | ---: | ---: |
| `median(numbers)` | 0.40 | 0.22 | 0.20 | 0.32 |
| `tapply(predictor, groups, mean)` | 0.75 | 0.55 | 0.55 | 0.65 |
| `records[records$key < 5, ]$value` | 0.30 | 0.13 | 0.13 | 0.22 |
| `read.csv(text = csv)$key` | 1.60 | 1.10 | 1.20 | 1.40 |
| `nchar(gsub('[0-9]+', 'X', text))` | 0.85 | 0.30 | 0.30 | 0.65 |
| `lengths(strsplit(text, '_', fixed = TRUE))` | 0.70 | 0.20 | 0.20 | 0.35 |
| `Mod(fft(x[1:8192]))` | 0.43 | 0.30 | 0.27 | 0.33 |

Plain numeric medians go directly to partial sorting. Data frames with
automatic row names and plain columns can share one set of row positions
across columns. The QR solver borrows dense inputs until it needs a
working copy. Binomial fits with every row contributing can build the
weighted design and response in one pass. [Model tests](../crates/r-base/tests/glm_structure.rs)
check zero weights and compare the fitted objects with a custom family.
The FFT completes each radix-four stride in one loop with the same
arithmetic order.

Fixed ASCII splits reuse interned fields. When `lengths()` only needs the
counts from a direct call to base `strsplit()`, R.rs can count fields
without materializing a list. The [allocation test](../crates/r-base/tests/regex_split_workspace.rs)
also checks that user functions and expressions with side effects still run.
Simple ASCII bracket expressions can skip capture processing in substitutions.
Slim moved from optimization level `s` to `2`, so its timings include both
code and compiler changes.

These 37 additional tests use the same vector `x` and 1,000-row model inputs
as the core tests. `numbers` takes the first 10,000 values of `x`. The data
frame, CSV and string vector contain 1,000 rows each. Groups use 20 keys.
The loop sums squared values in R. CSV input is a two-column string already
in memory. Timing excludes worker startup and downloads.

Single-factor tables can count the integer codes directly. The CSV reader
converts short signed decimal integers in one pass after scanning the fields.
[Workload tests](../crates/r-base/tests/fixtures/analysis-workloads.R) cover
empty levels, missing groups, quoted fields and mixed numeric formats.

<details>
<summary>Summary statistics and vectors</summary>

| R expression | Full (ms) | Slim (ms) | webR (ms) |
| --- | ---: | ---: | ---: |
| `sum(x)` | 0.24 | 0.25 | 1.57 |
| `mean(x)` | 0.27 | 0.26 | 4.30 |
| `sd(x)` | 1.22 | 1.11 | 10.11 |
| `median(numbers)` | 0.22 | 0.20 | 0.32 |
| `cor(U)` | 2.43 | 2.10 | 10.30 |
| `cumsum(x)` | 0.28 | 0.28 | 2.05 |
| `sqrt(abs(x))` | 0.47 | 0.50 | 0.90 |
| `log1p(abs(x))` | 1.13 | 1.15 | 1.23 |
| `ifelse(numbers > 0, numbers, 0)` | 0.33 | 0.30 | 0.43 |
| `numbers[numbers > 0]` | 0.12 | 0.12 | 0.14 |
| `match(numbers, numbers)` | 0.25 | 0.25 | 0.50 |
| `duplicated(numbers)` | 0.20 | 0.17 | 0.30 |

</details>

<details>
<summary>Tables, CSV and strings</summary>

| R expression | Full (ms) | Slim (ms) | webR (ms) |
| --- | ---: | ---: | ---: |
| `table(groups)` | 0.23 | 0.23 | 0.23 |
| `tapply(predictor, groups, mean)` | 0.55 | 0.55 | 0.65 |
| `rowsum(predictor, key)` | 0.20 | 0.20 | 0.27 |
| `records[records$key < 5, ]$value` | 0.13 | 0.13 | 0.22 |
| `aggregate(value ~ key, records, mean)$value` | 2.10 | 2.00 | 2.40 |
| `merge(records, lookup, by = 'key')$weight` | 1.40 | 1.30 | 2.00 |
| `read.csv(text = csv)$key` | 1.10 | 1.20 | 1.40 |
| `grepl('^sample_1[0-9]_', text)` | 0.20 | 0.20 | 0.30 |
| `nchar(gsub('[0-9]+', 'X', text))` | 0.30 | 0.30 | 0.65 |
| `lengths(strsplit(text, '_', fixed = TRUE))` | 0.20 | 0.20 | 0.35 |
| `as.integer(factor(text))` | 0.55 | 0.55 | 0.65 |

</details>

<details>
<summary>Iteration and matrices</summary>

| R expression | Full (ms) | Slim (ms) | webR (ms) |
| --- | ---: | ---: | ---: |
| `baseLoop(predictor)` | 0.30 | 0.25 | 0.40 |
| `vapply(abs(predictor), sqrt, 0.0)` | 0.35 | 0.35 | 0.40 |
| `apply(U, 2, mean)` | 1.25 | 1.00 | 1.50 |
| `colMeans(U)` | 0.15 | 0.15 | 0.35 |
| `rowSums(U)` | 0.15 | 0.15 | 0.40 |
| `chol(S)` | 0.90 | 0.95 | 1.10 |
| `svd(U, nu = 0, nv = 0)$d` | 0.80 | 0.80 | 0.90 |
| `Mod(fft(x[1:8192]))` | 0.30 | 0.27 | 0.33 |

</details>

<details>
<summary>Models and distributions</summary>

| R expression | Full (ms) | Slim (ms) | webR (ms) |
| --- | ---: | ---: | ---: |
| `predict(model, newdata = recordsNew)` | 0.70 | 0.67 | 0.70 |
| `coef(glm(flags ~ predictor, family = binomial()))` | 3.50 | 3.50 | 3.90 |
| `coef(lm(response ~ predictor, subset = predictor > 0))` | 0.90 | 0.90 | 1.25 |
| `dnorm(numbers)` | 0.27 | 0.27 | 0.33 |
| `pnorm(numbers)` | 0.30 | 0.30 | 0.40 |
| `unname(t.test(predictor)$statistic)` | 0.40 | 0.35 | 0.50 |

</details>

### Before and after

These separate Chromium checks ran two full R.rs builds alongside webR 0.6.1
in rotating order. Each cell is the median of three runs in ms per call.
The first seven rows compare `f1867dbef` with `e9a15566b`. The last four compare
`e9a15566b` with `755891734`. Batch sizes differ from the main suite, so
compare times within a row. These checks do not count toward the 57 results.

| Operation | Calls per batch | Before | After | webR |
| --- | ---: | ---: | ---: | ---: |
| LOESS, default | 2 | 8.50 | 6.30 | 8.15 |
| LOESS, degree 1 | 3 | 6.17 | 4.07 | 5.93 |
| LOESS, span 0.35 | 3 | 5.13 | 4.03 | 4.70 |
| LOESS, statistics disabled | 5 | 1.80 | 1.72 | 1.42 |
| Symmetric eigenvalues of `S` | 3 | 3.03 | 2.73 | 2.83 |
| `solve(S, b)` | 6 | 1.20 | 1.07 | 1.23 |
| `solve(S, b, tol = 0)` | 6 | 0.98 | 0.85 | 1.10 |
| `M[, c(4, 2, 4), drop = FALSE]` | 10 | 0.42 | 0.10 | 0.61 |
| `A[, 1:100]` | 20 | 0.13 | 0.04 | 0.11 |
| `predict(model, newdata = recordsNew)` | 30 | 0.59 | 0.56 | 0.57 |
| Prediction including subsetting to the first 100 rows | 30 | 0.67 | 0.66 | 0.59 |

`M` is `matrix(x, ncol = 10)` with row labels from 1 to 10,000.
[Whole-column selection](../crates/r-base/src/primitives/subset/array.rs)
copies contiguous numeric columns directly. It skips converting row labels
to strings for lookup when all rows are selected. This saves more time in
the matrix examples than in an entire prediction. webR still led on the
short prediction and on LOESS with `loess.control(statistics = "none")`.

### Data analysis

Run `pnpm bench:webr --data` for the five core operations and 15 new
[expressions](../website/scripts/benchmark-cases.mjs). The [three-run CSV](webr-data-benchmarks.csv)
covers the full and slim builds at `8f4abae6f` and webR 0.6.1. The original
57-case comparison above stays pinned to its published build.

Of the 15 new operations, both R.rs builds led by more than 5% on ten.
Short predictions came within 5%. webR was faster on `which()`, `cut()`,
`approx()` and LOESS with statistics disabled. With complete double columns,
`scale(U)` took 0.65 ms in both R.rs builds and 1.60 ms in webR. R.rs
computes all column norms together when they share a divisor. Missing
values still use per-column counts. The slim module at `8f4abae6f` was
8,699,066 bytes with Brotli, or 8,721,102 bytes including its loader.

A separate check compared the full runtime at `a46982e14` with `ef68761b2`
and webR 0.6.1 in the same Chromium session. Times are medians of three
runs in milliseconds per call. The ordered interval test includes building
the 10,000 breaks on each call. The `--data` suite prepares those breaks
before timing.

| Operation | Calls per batch | Before | After | webR |
| --- | ---: | ---: | ---: | ---: |
| `findInterval(x, grid)`, 100,000 values and 501 breaks | 3 | 13.87 | 1.40 | 4.60 |
| `findInterval(j, seq(1, 100000, by = 10))`, ordered | 4 | 248.55 | 0.57 | 0.98 |
| `rank(x)`, 100,000 doubles | 3 | 19.60 | 3.87 | 15.57 |
| Rank integer values with ties, maximum rank | 4 | 12.30 | 3.35 | 13.85 |
| First 100 rows of a 100,000-row frame, then extract `x` | 6 | 0.28 | 0.13 | 0.22 |
| Predict from the first 100 rows, including slicing | 8 | 0.90 | 0.81 | 0.80 |
| `aperm(U)`, 1,000 × 16 matrix | 4 | 0.75 | 0.18 | 0.30 |
| Permute a 100 × 50 × 20 array to axes 3, 1, 2 | 3 | 4.73 | 0.73 | 1.40 |
| `apply(U, 2, mean)` | 2 | 1.55 | 0.90 | 1.70 |
| `sweep(U, 2, colMeans(U))` | 5 | 1.04 | 0.44 | 0.78 |
| `scale(U)` | 4 | 3.07 | 1.25 | 1.75 |
| `which(x > 0)` | 6 | 0.45 | 0.43 | 0.37 |
| `cut()` on 10,000 values with 20 bins | 4 | 1.10 | 1.13 | 0.75 |
| LOESS with statistics disabled | 5 | 1.96 | 2.08 | 1.68 |

Ordered queries can walk the breakpoints once. Unordered queries use binary
search. Numeric ranks reuse the stable ordering code. Array permutations
advance through the source by stride, which also reduces the work inside
`scale()` and `sweep()`. The short prediction spent less time slicing its
input. When we prepared the subset ahead of time, prediction alone took
0.70 ms before and 0.71 ms after.

### Matrix products in Wasm

On the same benchmark, the full build went from 76.65 to 1.47 ms for
`A %*% B` and from 39.67 to 0.82 ms for `crossprod(A)` between
`1e62d9f6a` and `32387b8f5`. The slim build went from 74.90 to 1.88 ms
and from 38.82 to 1.05 ms respectively.

For real matrix products, Wasm now rounds the multiplication before
the addition, matching webR 0.6.1. This avoids a software fused multiply-add
inside the dot product. The order of summation is unchanged. Cancellation
can expose a difference from a fused native BLAS. For example,
`-1 + (1 + 2^-27) * (1 - 2^-27)` gives zero with separate rounding and
`-2^-54` with a fused multiply-add. The [browser regression test](../website/tests/fixtures/wasm-matrix-products.R)
covers this case, non-finite values and rectangular matrices.
The Wasm QR, Euclidean distance and symmetric reduction kernels also round
products separately. FFT butterflies and the inner loops for LOESS distances,
weights and column norms use the same rounding. LOESS accumulates contiguous
dot products sequentially on Wasm. For complex magnitudes, Wasm uses the
square root of the sum of squares when both absolute components lie between
`1e-150` and `1e150`. It uses scaled `hypot` outside that range.
These changes can affect the last bits of a result. Native builds retain
their previous rounding and reduction order.

### What the modules contain

| File | Raw bytes | Brotli bytes |
| --- | ---: | ---: |
| R.rs full Wasm | 20,086,999 | 10,605,575 |
| R.rs slim Wasm | 17,176,852 | 8,694,653 |
| webR `R.wasm` | 18,653,928 | 11,733,949 |
| webR `libRblas.so` | 384,530 | 55,226 |
| webR `libRlapack.so` | 1,895,617 | 505,099 |

The slim loader adds 22,036 bytes. Chromium fetched **8,716,689 bytes** for the
compressed module and uncompressed loader in the slim smoke test.

The table compares the three Wasm cores using Brotli quality 11
and a 4 MiB window. The two webR libraries are separate downloads. JavaScript,
the rest of the virtual filesystem and the page UI are outside this comparison.
The default build omits the full base manual and six package maintenance
functions. [R.rs Extended](../website/README.md#rrs-extended) includes them.

BLAS supplies operations such as matrix multiplication. LAPACK uses these
operations to solve linear systems and factor matrices. R.rs implements
[dense products](../crates/r-base/src/primitives/matrix/algebra.rs) and
[real linear solves](../crates/r-base/src/primitives/linalg.rs) in Rust.
It uses [faer](../crates/r-stats/src/qr.rs) for other operations including
singular value decomposition. The browser tests measure complete R calls,
so the timings include more than the underlying numerical routines.

## Native GNU R and OpenBLAS

The native release build based on `5816ae07a` ran against GNU R 4.6.2 with
OpenBLAS 0.3.34 on an Apple M2 Max. All 83 cases passed the output checks
in three runs. The comparison excludes startup, package installation and
browser overhead. For each expression, divide its three-run median in R.rs
by its three-run median in GNU R. A ratio below 1 means R.rs was faster.

| Native suite | Previous build (`29089fb7c`) | Current build (`5816ae07a`) |
| --- | ---: | ---: |
| Faster than GNU R | 44 | 51 |
| Over 30% slower | 21 | 6 |
| Median ratio | 0.98× | 0.92× |
| Largest ratio | 1.73× | 1.44× |
| Extra time across slower cases | 3.05 ms | 1.50 ms |

Counting each expression once, the medians sum to 27.18 ms for R.rs and
62.23 ms for GNU R. R.rs saved 36.55 ms across the faster cases. A few
large wins heavily influence that sum. The median ratio gives each
expression equal weight.

The largest relative gap was `as.numeric(determinant(S)$modulus)`.
The largest time difference in GNU R's favor was 0.300 ms per call
for `eigen(S, symmetric = TRUE, only.values = TRUE)$values`. Counts use
the medians in the CSV before rounding ratios for display.

Individual runs varied. R.rs won 50, 51 and 51 cases. The simple
`lm(response ~ predictor)` benchmark ranged from 0.214 to 0.585 ms in
R.rs. Its three-run median was 0.250 ms.

The speed-optimized slim Wasm module built alongside this run measured
8,742,261 bytes after Brotli compression. The browser timings above
are from the builds identified in their respective sections.

The native run and slim build included a local change to the `is.object`,
`is.complex` and `is.raw` metadata checks in `objects_s4.rs` alongside the
optimization commits.

[Download all 83 native timings and individual runs](native-benchmarks.csv).
The first six rows show every case above 1.30×. Ratios divide
the R.rs median by the GNU R median.

| R expression | R.rs (ms) | GNU R (ms) | Ratio |
| --- | ---: | ---: | ---: |
| `as.numeric(determinant(S)$modulus)` | 0.2845 | 0.1972 | 1.443× |
| `fitted(loess(response ~ predictor, control = loess.control(statistics = 'none')))` | 0.5668 | 0.3985 | 1.422× |
| `qr(U)$qr` | 0.1314 | 0.0978 | 1.344× |
| `crossprod(A)` | 0.2661 | 0.1992 | 1.336× |
| `solve(S, b)` | 0.4419 | 0.3309 | 1.335× |
| `Mod(fft(x[1:8192]))` | 0.1282 | 0.0983 | 1.304× |
| `eigen(S, symmetric = TRUE, only.values = TRUE)$values` | 1.4477 | 1.1480 | 1.261× |
| `merge(records, lookup, by = 'key')$weight` | 0.0548 | 0.4712 | 0.116× |
| `table(groups)` | 0.0199 | 0.0250 | 0.796× |
| `read.csv(text = csv)$key` | 0.2520 | 0.2450 | 1.029× |
| `lm.fit(X, response)$coefficients` | 0.0347 | 0.0363 | 0.956× |
| `coef(lm(response ~ group + predictor, data = df))` | 0.3495 | 0.3366 | 1.038× |
| `coef(lm(response ~ predictor, weights = predictor + 2))` | 0.2816 | 0.2504 | 1.125× |
| `coef(lm(response ~ log(predictor + 2)))` | 0.2638 | 0.2133 | 1.237× |
| `coef(lm(response ~ predictor))` | 0.2503 | 0.2066 | 1.212× |
| `aperm(array(x, c(100, 50, 20)), c(3, 1, 2))` | 0.1865 | 0.3285 | 0.568× |
| `cummin(x)` | 0.0817 | 0.1253 | 0.652× |
| `chol(S)` | 0.1901 | 0.1489 | 1.277× |
| `A %*% B` | 0.3940 | 0.3529 | 1.116× |
| `rank(x)` | 2.0502 | 12.1242 | 0.169× |

Numeric joins now index the right table once and compare numeric keys
directly. The merge benchmark checks the weight column. Separate tests
with duplicate keys found the same rows and multiplicities as GNU R,
with some differences in the order of ties and unsorted results.

Linear models use the same code to label the response and design
matrix and assemble full-rank fits in Rust. QR and LU process several columns
together while preserving the order of each sum. The [array tests](../crates/r-base/tests/fixtures/selection-and-arrays.R)
cover missing values, signed zeros and partial blocks. The [CSV tests](../crates/r-base/tests/scan_read_table_quotes.rs)
check quotes, empty fields, partial reads and changes of type late in a file.

The native tests caught a `cut()` boundary difference. GNU R on arm64
fuses the multiply and add in `seq.int()` interpolation. R.rs now matches
that rounding when constructing the breaks. The [regression test](../crates/r-base/tests/seq_length.rs)
checks the interval assignment. Separate byte comparisons with the previous
R.rs build covered QR factors, ranks, scaling, matrix products and reductions.
The largest absolute difference from local GNU R in the tested correlation
and covariance matrices was about `1.1e-16`.

Build the native release CLI from the repository root. Both runners share
the [same 83 expressions](../website/scripts/benchmark-cases.mjs).

```sh
scripts/cargo_dev.sh build --release -p r-host-cli
cd website
pnpm bench:native --extended --models --workloads --data --vectors
```

Set `RSCRIPT` to the GNU Rscript executable if it is outside your PATH.
Set `R_HOST_CLI` to compare another CLI build. The [runner](../website/scripts/benchmark-native.mjs)
sets `LC_ALL=C` for consistent string sorting. It sets both
`OPENBLAS_NUM_THREADS=1` and `OMP_NUM_THREADS=1` in the child processes
so OpenMP builds of OpenBLAS also use one thread. It times the R loops
with `Sys.time()` after startup and setup. Each batch repeats the expression four times as often
as the browser harness to reduce timer overhead. It discards three warmup
batches and keeps the median of seven. Result checks run outside the timer.
A missing measurement or mismatch in the length, sum, sum of squares,
position-weighted sum or sampled values fails the run.

### Vector and matrix operations

The `--vectors` option adds 11 operations on 100,000 values to the five core
benchmarks. Run `pnpm bench:native --vectors` or `pnpm bench:webr --vectors`
from `website/`. Each number below is the median of [three runs](vector-benchmarks.csv)
with just that option. The tables in this section compare the earlier
builds shown below. The [current native results](native-benchmarks.csv)
include the subsequent garbage collector changes and measure these calls
at the end of the 83-case session.

**Native time per call, in milliseconds**

| Expression | Before (`b37634ab8`) | After (`f874d9551`) | GNU R | R.rs speedup |
| --- | ---: | ---: | ---: | ---: |
| `cbind(x, x)` | 28.6615 | 0.1064 | 0.1052 | 269.4× |
| `rbind(x, x)` | 28.6801 | 0.1862 | 0.2601 | 154.0× |
| `as.numeric(table(codes))` | 23.2935 | 0.4056 | 2.0357 | 57.4× |
| `match(codes, 1:100)` | 1.1068 | 0.0753 | 0.2677 | 14.7× |
| `x[-(1:100)]` | 1.1405 | 0.0500 | 0.1803 | 22.8× |
| `head(x, 100)` | 0.0167 | 0.0047 | 0.0022 | 3.6× |
| `tail(x, 100)` | 0.0180 | 0.0049 | 0.0026 | 3.7× |
| `abs(x)` | 0.2872 | 0.0642 | 0.0341 | 4.5× |
| `cummin(x)` | 0.5006 | 0.2049 | 0.1277 | 2.4× |
| `cummax(x)` | 0.4974 | 0.2095 | 0.1261 | 2.4× |
| `cumprod(1 + 0.00001 * x)` | 0.7846 | 0.3630 | 0.1989 | 2.2× |

The speedup compares the two R.rs builds. Matrix binding now writes into
one output buffer and formats numbers only for character results. Dense
integer groups use a bounded lookup table. Negative indexing copies runs
of retained elements instead of searching the exclusions for every row.
The [regression cases](../crates/r-base/tests/fixtures/selection-and-arrays.R)
cover recycling, missing values, sparse keys and S3 methods.

**Chromium time per call, in milliseconds**

The browser runs used the same inputs, the full and speed-optimized slim
builds of R.rs at `f874d9551`, and webR 0.6.1. The browser timer includes
worker communication, so short calls are sensitive to timer resolution.
The slim module was 8,703,620 bytes after Brotli compression.

| Expression | Full | Slim | webR |
| --- | ---: | ---: | ---: |
| `cbind(x, x)` | 0.60 | 0.65 | 2.10 |
| `rbind(x, x)` | 0.70 | 0.65 | 2.25 |
| `as.numeric(table(codes))` | 0.85 | 0.85 | 4.65 |
| `match(codes, 1:100)` | 0.22 | 0.22 | 0.80 |
| `x[-(1:100)]` | 0.22 | 0.20 | 0.90 |
| `head(x, 100)` | 0.02 | 0.02 | 0.03 |
| `tail(x, 100)` | 0.02 | 0.02 | 0.03 |
| `abs(x)` | 0.17 | 0.17 | 0.42 |
| `cummin(x)` | 0.52 | 0.52 | 0.68 |
| `cummax(x)` | 0.52 | 0.52 | 1.00 |
| `cumprod(1 + 0.00001 * x)` | 0.55 | 0.55 | 3.85 |

### Earlier native comparison

This earlier Apple Silicon run compared the native Rust CLI at `a4e4cd0e9`
with Homebrew GNU R 4.6.2 linked against OpenBLAS. Each value is the median
of seven runs timed with `Sys.time()`. The outputs matched on all ten workloads.
These numbers describe native executables. For Wasm, use the Chromium results above.

| Workload | GNU R 4.6.2 | Rust | Rust / GNU |
| --- | ---: | ---: | ---: |
| `scalar_loop_50000` | 9.516 ms | **0.776 ms** | **0.08×** |
| `sum_dense_250000_x16` | 8.841 ms | **0.081 ms** | **0.01×** |
| `sum_seq_250000_x100` | 9.107 ms | **0.204 ms** | **0.02×** |
| `sum_colon_250000_x100` | 9.335 ms | **0.225 ms** | **0.02×** |
| `unlist_15000` | 0.639 ms | **0.255 ms** | **0.40×** |
| `vec_arith_250000` | 2.590 ms | **1.325 ms** | **0.51×** |
| `crossprod_150` | 0.526 ms | **0.309 ms** | **0.59×** |
| `lapply_closure_15000` | 16.336 ms | **14.925 ms** | **0.91×** |
| `lapply_unlist_15000` | 17.027 ms | **16.613 ms** | **0.98×** |
| `grouped_agg_20000` (cold 1st call) | 5.532 ms | 12.487 ms | 2.26× |

With `stats::model.frame` loaded, grouped aggregation took about 7 ms in Rust
and 5.5 ms in GNU R. The sequence reductions benefit from closed-form sums
and lazy ALTREP ranges.

## Local performance reports

The current performance report compares R scripts with GNU R and measures
the Android shared library. The earlier embedding probe covered:

- session startup
- scalar evaluator loops
- vector summary work
- pure-R package loading through Android library paths
- Android headless PNG plot rendering
- four independent sessions running in parallel
- arena active-node and retained-byte snapshots
- Android `libr_uniffi.so` release artifact size

Run the quick local regression check:

```bash
scripts/performance_report.sh --quick --check
```

Run the fuller local report:

```bash
scripts/performance_report.sh --check
```

Artifacts are written to:

- `target/performance/stock-r/stock-r-performance-summary.md`
- `target/performance/stock-r/stock-r-performance-summary.json`
- `target/performance/android-artifact-size.md`
- `target/performance/android-artifact-size.json`

The thresholds are deliberately loose. They are intended to catch accidental
order-of-magnitude regressions while avoiding flaky CI-style failures on normal
developer machines. Treat a threshold failure as a prompt to inspect the report,
not as a calibrated benchmark claim.

`cargo bench -p r-runtime --bench bench_eval` remains available for lower-level
evaluator and allocation timing.

## Stock R Comparison

Use the stock-R comparison harness when you need a C R vs Rust runtime view:

```bash
scripts/compare_stock_r_performance.sh --iterations 5 --check
```

This is separate from the Rust-only regression report. It runs `Rscript` and
the Rust conformance runner on the same small R programs, requires matching
output before reporting a case as comparable, and writes:

- `target/stock-r-performance/stock-r-performance-summary.md`
- `target/stock-r-performance/stock-r-performance-summary.json`

Treat the ratios as local directional measurements. They include process
startup, parsing, evaluation, and printing, so they are useful for Android-style
embedding work but not a replacement for lower-level profiler runs.

## Grouped aggregation at `496560cf0`

The 20,000-row, 20-group `aggregate(value ~ group, d, sum)` workload
matched pinned GNU R on native ARM and production Wasm. R.rs now assigns each
row to its group in one pass and reuses typed factor codes and interned ASCII
labels. The ordinary path still handles classed values, arbitrary encodings,
and method dispatch.

| Runtime | Baseline `f12e7175a` | `496560cf0` | Speedup |
| --- | ---: | ---: | ---: |
| Native ARM | 16.18 ms | 6.43 ms | 2.52× |
| Production Wasm in Node | 12.61 ms | 6.59 ms | 1.91× |

Pinned GNU R took 7.17 ms in the paired native run. The table reports median
thread or process CPU time on an Apple M2 Max. These ratios describe this
workload.

Fresh Wasm sessions in Node took 76.16 ms before and 71.42 ms after in
constructor CPU time. Requests 6 through 29 used 0.265 ms and 0.262 ms.
In Chromium, median elapsed time for that range was 0.20 ms on both builds.
These runs reuse the compiled module and compare against `f12e7175a`.
[Benchmark and verification receipt](ci-checkpoints/gnu-parity-and-aggregation-496560cf.json)

## Standalone Wasm list flattening at `38889351`

| 15,000-result workload | Old Wasm | Previous Wasm | Current Wasm | Speedup over old |
| --- | ---: | ---: | ---: | ---: |
| Single flatten in an isolated warmed session | 1.075 ms | 0.504 ms | 0.477 ms | 2.25× |
| Single flatten after other workloads | 1.444 ms | 0.971 ms | 0.596 ms | 2.42× |
| Sixteen flattens in one request after other workloads | 7.476 ms | 1.780 ms | 1.299 ms | 5.75× |

The old baseline is `6619f653` and the previous build is `107b51004`.
All timed output matches pinned GNU R. The callback results are created
before timing. Each value is the median of three runs of 36 paired
production-Wasm CPU samples.

GNU R's `do_unlist` selects the result type and fills a typed vector.
R.rs already copied plain scalar values directly, but its bounded sessions
traced each retained boxed result at the statement boundary. Collection
and edge tracing were 1,562 of 2,316 samples in the pre-change Wasm profile.
The collector now marks plain atomic list children from generation metadata
without reading their full slots. Mutable access clears the entry so a later
attribute or type change receives the ordinary trace. This uses four bytes
of metadata per arena slot. Collection timing and admission checks are
preserved.

The candidate passed 373 scoped release tests, Clippy with warnings
denied, 62 Chromium tests, and all 20 everyday workflows on both targets.
The concurrent `seq()` fix moved the upstream `simple-true.R` driver to
passing. The other upstream statuses and all portable Wasm statuses stayed
the same. [Benchmark and verification receipt](ci-checkpoints/wasm-standalone-unlist-38889351.json)

## Guarded callbacks and scalar flattening at `107b5100`

| Warmed workload | Pinned GNU R | ARM before | ARM after | Production Wasm before | Production Wasm after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Apply and flatten 15,000 numeric callback results | 10.22 ms | 11.03 ms | 1.42 ms | 14.39 ms | 2.48 ms |
| Apply and flatten with a forwarded named argument | 7.94 ms | 13.51 ms | 0.86 ms | 19.44 ms | 2.39 ms |
| Apply 15,000 numeric callbacks | 6.08 ms | 6.24 ms | 0.65 ms | 14.79 ms | 3.01 ms |
| Flatten one 15,000-result list | 0.70 ms | 1.20 ms | 0.14 ms | 1.90 ms | 1.30 ms |
| Flatten the same list 16 times in one request | 4.54 ms | 7.51 ms | 0.71 ms | 8.49 ms | 2.05 ms |
| Flatten 20,000 previously boxed real values | 0.57 ms | 0.90 ms | 0.41 ms | 1.42 ms | 0.91 ms |

The baseline is `6619f653`. All timed output matched GNU R.
Each median uses 24 samples on an Apple M2 Max. The Wasm timings include
the host's per-request processing, which matters for a single `unlist()`.

GNU R's `do_lapply` reuses its callback call structure. R.rs starts with an
ordinary callback activation, then verifies the operators and captured numeric
values used by a bounded scalar expression. Successful iterations allocate only
the result. An exceptional operand or resource limit resumes the ordinary
evaluator at the same index. Collection still runs at its usual boundaries.
`unlist()` copies flat homogeneous integer and real scalars directly when no
name processing is needed.

The candidate passed 371 scoped release tests, Clippy with warnings denied,
62 Chromium tests, and 20 everyday workflows on both targets. The complete
GNU upstream inventory stayed at 16 passes, 39 failures, and 30 skips.
The portable Wasm suite kept the same 144 of 168 passing cases per generation.
[Benchmark and verification receipt](ci-checkpoints/guarded-apply-and-unlist-107b5100.json)

## Reductions and callbacks at `6619f653`

| Warmed workload | Pinned GNU R | ARM before | ARM after | Production Wasm before | Production Wasm after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sum a 250,000-element sequence | 0.03 ms | 0.38 ms | 0.02 ms | 0.73 ms | 0.38 ms |
| Sum the sequence 100 times | 0.88 ms | 30.57 ms | 0.12 ms | 32.69 ms | 0.66 ms |
| Sum a materialized 250,000-value vector | 0.42 ms | 0.33 ms | 0.26 ms | 0.70 ms | 0.58 ms |
| Sum the dense vector 16 times | 6.87 ms | 4.96 ms | 3.67 ms | 5.65 ms | 4.25 ms |
| Apply and flatten 15,000 closure results | 4.82 ms | 9.98 ms | 6.46 ms | 21.60 ms | 13.86 ms |
| Apply and flatten with a forwarded named argument | 6.57 ms | 13.89 ms | 10.32 ms | 27.30 ms | 19.01 ms |
| Group and summarize 20,000 rows | 3.37 ms | 10.00 ms | 10.10 ms | 10.02 ms | 9.90 ms |

These are paired median CPU times on an Apple M2 Max against
`fdb96834`. Every timed output matched GNU R.
The dense-vector case materializes the sequence before timing.

GNU R's `compact_intseq_Sum` and `compact_realseq_Sum` use the sequence
endpoints in `altclasses.c` at `bac583951b72`. R.rs now retains
the same closed-form summary when it creates a verified dense integer
sequence or widens it to real. Mutable heap access invalidates that
summary. Ordinary real sums run in order and inspect the missing-value
payload when needed. Integer sums promote to real when the result
exceeds the nonmissing integer range.

GNU R's `do_lapply` reuses its callback call structure. R.rs shares
the forwarded argument cells and stores one-binding frames inline.
Passing the callback identity through `lapply()` lets the evaluator reuse
its compiled body and report the function through `sys.function()`.
Nested scalar arithmetic uses the compiled path when the operators
and operands permit it. Lazy arguments, classed operands, and masked
operators still go through the ordinary evaluator when the guards fail.

Fresh Wasm sessions with the module loaded took
53.32 ms before and 54.05 ms after.
The benchmark includes statement-boundary processing on Wasm.
For fresh sessions, the median of scalar requests 6 through 29 rose
from 0.28 ms to 0.72 ms. Requests 97 through 120 took about 0.24 ms
on both builds. This early latency is tracked in `rport-2pc4u`.
The callback follow-up is recorded in the guarded callbacks checkpoint above.

The candidate passed 381 scoped release tests, Clippy
with warnings denied, 62 Chromium tests, and all 20 everyday workflows
on both targets. The full GNU upstream inventory recorded 16 passes,
39 failures, and 30 skips. The portable Wasm suite passed
144 of 168 contracts in each generation.
[Benchmark and verification receipt](ci-checkpoints/reductions-and-callbacks-6619f653.json)

## Package collection and real vector arithmetic at `32897ece`

| Warmed workload | Pinned GNU R | ARM before | ARM after | Production Wasm before | Production Wasm after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arithmetic on 250,000 real values | 1.21 ms | 3.38 ms | 1.90 ms | 9.87 ms | 2.50 ms |
| Same arithmetic in one top-level expression | 1.03 ms | 3.35 ms | 1.64 ms | 5.08 ms | 1.58 ms |
| Arithmetic on 250,000 named values | 0.78 ms | 0.91 ms | 0.77 ms | 7.29 ms | 2.68 ms |
| Sum 250,000 real values | 0.11 ms | 0.54 ms | 0.48 ms | 5.14 ms | 1.25 ms |
| Group and summarize 20,000 rows | 6.43 ms | 17.02 ms | 15.90 ms | 23.22 ms | 13.30 ms |
| Cross-product of a 150 × 150 matrix | 1.96 ms | 3.05 ms | 2.70 ms | 7.98 ms | 3.96 ms |
| Apply and flatten 15,000 closure results | 7.60 ms | 16.00 ms | 16.42 ms | 34.54 ms | 30.56 ms |
| Accumulate 50,000 loop iterations | 5.66 ms | 1.48 ms | 1.58 ms | 8.02 ms | 4.26 ms |

These are paired median CPU times on an Apple M2 Max against
`c3218d10`. Every timed result matched pinned GNU R.
The same vector script is timed with two top-level statements and one.
With browser resource caps applied on native ARM, the two-statement
case went from 11.45 ms to 3.02 ms.

Collection marks live slots in a compact generation table. A reusable
trace covers strongly reachable package objects and is discarded before
a cached slot can be mutated. Each collection traces the global frame,
other mutable environments, providers, and weak references from that
snapshot. The cached roots are checked against the current package roots,
including after namespace registration and removal.

Real arithmetic selects its operator before the element loop. Reductions
borrow ordinary input vectors, and arithmetic borrows names while
checking whether they need to be truncated.

With the Wasm module already loaded, a fresh session and scalar evaluation
went from 67.00 ms to 66.64 ms.
A scalar evaluation in a reused Wasm session went from
4.32 ms to 0.61 ms. The standalone wide sum took 1.25 ms in Wasm
and 0.11 ms in GNU R. The remaining reduction cost is tracked in
`rport-rjzn5`.

The candidate passed 377 affected release tests,
Clippy with warnings denied, all 62 Chromium tests,
and all 20 everyday workflows on both targets. The upstream inventory
recorded 16 passes, 39 failures, and 30 skips.
The portable Wasm suite passed 144 of 168 contracts
in each generation. Each upstream and portable case matched its
baseline status.
[Benchmark and verification receipt](ci-checkpoints/gc-and-vector-performance-32897ece.json)

## Collector, callbacks, and list flattening at `77a64ea0`

| Warmed workload | Pinned GNU R | ARM before | ARM after | Production Wasm before | Production Wasm after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Flatten 20,000 real scalars | 0.69 ms | 10.18 ms | 1.11 ms | 16.36 ms | 5.77 ms |
| Apply and flatten 15,000 closure results | 7.77 ms | 20.47 ms | 14.69 ms | 42.61 ms | 30.95 ms |
| Accumulate 50,000 loop iterations | 5.11 ms | 0.89 ms | 0.86 ms | 11.07 ms | 7.23 ms |
| Arithmetic on 250,000 real values | 0.94 ms | 4.15 ms | 4.05 ms | 13.14 ms | 10.55 ms |
| Group and summarize 20,000 rows | 4.82 ms | 13.67 ms | 16.11 ms | 24.37 ms | 20.11 ms |
| Cross-product of a 150 × 150 matrix | 1.57 ms | 2.49 ms | 2.29 ms | 9.06 ms | 7.70 ms |

These paired median CPU times compare `77a64ea0` with `785fd5db`
on an Apple M2 Max. All timed outputs matched pinned GNU R. Each runtime
reused its session for 5 warmups and 24 timed samples per workload.

The baseline profile showed a full arena scan for weak references after
tracing roots and repeated numeric formatting beneath `unlist()`. The
collector records weak references during marking and retains its finalizer
ordering and budget checks. Unary positional closures skip general argument
matching and still bind ordinary lazy promises. List flattening converts
elements only to the final output type.

A ready scalar evaluation with browser resource caps on native ARM took
6.55 ms before and 4.72 ms after.
The same workload took 5.37 ms before and 3.76 ms after in Wasm.
Fresh Wasm sessions with the compiled module loaded took
80.77 ms before and 71.23 ms after.
The native grouped summary varied by session workload. A 64-sample repeat
in fresh sessions dedicated to grouping took 17.60 ms before
and 16.44 ms after.

Statement-boundary collection remains the largest cost in the sampled
250,000-value arithmetic workload. Follow-up is tracked in rport-a98jf.

The candidate passed both GNU R regression fixtures on native and
production Wasm, 374 affected release tests, all 62 Chromium tests,
and all 20 everyday workflows on both targets. The full pinned upstream
inventory recorded 16 passes, 39 failures, and 30 skips.
The portable suite passed 144 of 168 contracts in each of two generations.
[Benchmark and verification receipt](ci-checkpoints/collector-and-callback-performance-77a64ea0.json)

## Integer scalar loops at `636c7471`

| Warmed 50,000-iteration workload | Native ARM before | Native ARM after | Production Wasm before | Production Wasm after |
| --- | ---: | ---: | ---: | ---: |
| Scalar accumulation | 28.32 ms | 0.98 ms | 60.11 ms | 9.22 ms |
| Same loop with a braced body | 32.88 ms | 0.85 ms | 89.85 ms | 18.75 ms |

These paired median CPU times compare `636c7471` with `81f9c32c` on an
Apple M2 Max. Pinned GNU R with its default JIT took 3.78 ms on the first
workload. All timed results matched its output.

The fast path resolves the operators and invariant operands once. It
keeps the counter and accumulator as scalars and writes their completed
values back before returning or resuming in the evaluator. Cancellation
and time limits are checked on every iteration. Operator masking, active
or locked bindings, unsupported operand types and GC pressure use the
ordinary evaluator. The regression fixture covers a completed loop, an
interpreter continuation after an unboxed prefix, vector operands,
integer overflow and a masked operator.
[Benchmark and verification receipt](ci-checkpoints/unboxed-integer-loops-636c7471.json)

## Wasm startup and scalar loops at `81f9c32c`

| Workload | Previous build | Current build |
| --- | ---: | ---: |
| Fresh production Wasm session | 60.55 ms | 58.86 ms |
| Warmed 50,000-iteration loop on native ARM | 46.86 ms | 26.98 ms |
| Warmed 50,000-iteration loop in production Wasm | 141.56 ms | 65.27 ms |

The table shows paired median CPU times on an Apple M2 Max against
`1ba0deb5`. With the module loaded, each fresh Wasm measurement creates
a session, evaluates a scalar expression and closes the session. The
earlier `cf028ef8` startup build took 60.46 ms in that same run. Bootstrap
reuses the lexer's character buffer and shares immutable constants among
lazy package promises within each session.

GNU R took 4.67 ms with its default JIT and 11.10 ms with JIT off. Its
bytecode has dedicated loop and variable instructions. Rport's compiler
previously sent the assignment and nested arithmetic through ordinary
calls. It now executes bounded scalar assignments directly when the
operators and bindings allow it. Dense symbol ranges use a direct
binding index. A sample of the optimized loop still shows time in
binding lookup, scalar expression evaluation and garbage collection.
[Benchmark and verification receipt](ci-checkpoints/wasm-startup-and-scalar-loop-81f9c32c.json)

## Evaluator performance on ARM at `1ba0deb5`

Sampling the release evaluator showed time in allocation, temporary GC
roots, and class attribute lookups. Small root frames now hold handles
inline. Arithmetic reads directly from existing numeric buffers, and
integer loops box each value as the loop reaches it.

| Workload | Native before | Native after | Wasm before | Wasm after |
| --- | ---: | ---: | ---: | ---: |
| Warmed 50,000-iteration loop | 87.52 ms | 57.90 ms | 145.00 ms | 115.70 ms |
| Warmed 15,000 closure calls | 31.39 ms | 22.57 ms | 51.84 ms | 41.40 ms |
| Warmed 250,000-value arithmetic | 6.98 ms | 4.43 ms | 16.01 ms | 15.58 ms |
| Warmed 20,000-row grouped summary | 14.61 ms | 10.67 ms | 27.78 ms | 24.77 ms |
| Break at the first of 100,000 integer values | 1.65 ms | 0.057 ms | 18.30 ms | 13.12 ms |

The table shows median CPU time on an Apple M2 Max against `cf028ef8`.
Each timed result matched pinned GNU R. The warmed scalar loop took
4.16 ms in GNU R, making native Rport 13.9× slower for that workload.
Native cold startup took 76.44 ms before and 76.38 ms after. The fresh
Wasm session took 80.29 ms before and 83.84 ms after.

On production Wasm, a loop that exits after the first of 250,000 integer
values now completes under the default arena node cap. The baseline
reached the cap preparing the loop. The receipt includes the programs,
CPU and elapsed time samples, and paired GNU R results.
[ARM performance and verification receipt](ci-checkpoints/arm-renderer-performance-1ba0deb5.json)

## Startup and evaluation improvements at `cf028ef8`

Large environment frames now index binding positions while retaining
insertion order. The build expands the 108 bundled datasets once. Every
expanded frame matched the original packed record byte for byte, and
each session still materializes its own R objects.

| Workload | Before | After |
| --- | ---: | ---: |
| Native process startup and scalar expression | 66.6 ms | 61.8 ms |
| Native warmed 50,000-iteration loop | 134.8 ms | 71.2 ms |
| Native warmed 15,000 closures | 36.1 ms | 25.9 ms |
| Production Wasm fresh session and scalar expression | 179.7 ms | 171.6 ms |
| Production Wasm warmed 50,000-iteration loop | 394.3 ms | 229.2 ms |
| Production Wasm warmed 15,000 closures | 105.5 ms | 68.9 ms |

The before build is `fb3a4bb7`. The table shows median elapsed time on
an Apple M2 Max. The fresh Wasm measurement reuses the compiled module,
and its median thread CPU time fell from 92.1 ms to
83.3 ms. Under gzip level 9, the production Wasm
asset grew by 19,992 bytes. In a separate paired comparison of the
warmed scalar loop, pinned GNU R took 4.39 ms and Rust took
81.60 ms.
[Performance and verification receipt](ci-checkpoints/runtime-performance-cf028ef8.json)

## GNU R comparison at `fb3a4bb7`

The release build and the pinned GNU R oracle both produced the expected
outputs on a Apple M2 Max under macOS. In the eight short command-line
cases, Rust used 0.49–0.90× GNU R's median elapsed time. The
fresh-process scalar case took 64.7 ms in Rust and 126.3 ms in GNU R.
Each measurement includes launching the process.

The warmed comparisons reuse one session per runtime. They alternate
measurement order and check every output. GNU R uses its default JIT.

| Workload | GNU R median | Rust median | Rust / GNU R |
| --- | ---: | ---: | ---: |
| 50,000-iteration R loop | 3.11 ms | 142.08 ms | 45.7× |
| 15,000 closure calls via `lapply()` | 4.37 ms | 31.89 ms | 7.3× |
| 250,000-value vector arithmetic | 0.81 ms | 7.63 ms | 9.4× |
| 20,000-row grouped `aggregate()` | 3.69 ms | 10.56 ms | 2.9× |
| 150 × 150 cross-product | 1.47 ms | 2.32 ms | 1.6× |

Turning off GNU R's JIT narrowed the scalar loop gap to 14.2×.
A four-second sample of the Rust loop recorded
`EnvFrame::get_binding` as the leaf frame in 841 of 1,596 samples.
A safe Rust implementation can index large frames while preserving
binding enumeration order. Lookups must still honor shadowing, active and
locked bindings, and promise evaluation. Every optimized path needs the
same pinned GNU R output checks and the existing runtime safety gates.
[Benchmark receipt](ci-checkpoints/gnu-r-performance-fb3a4bb7.json)

## Historical embedding snapshot

The former embedding probe collected these measurements. The current
report uses the stock-R comparison and Android artifact-size checks.

| Workload | Category | Iterations | Avg ms | Arena nodes | Arena bytes | Output bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `startup_session` | startup | 10 | 0.253 | 0 | 0 | 0 |
| `eval_scalar_loop` | eval | 10 | 0.012 | 1580 | 93760 | 8 |
| `eval_vector_summary` | eval | 10 | 0.098 | 1735 | 273820 | 24 |
| `package_load_fresh_session` | package | 10 | 0.321 | 1282 | 71897 | 6 |
| `plot_render_png` | plot | 10 | 9.564 | 1822 | 104848 | 32689 |
| `parallel_four_sessions` | parallel | 10 | 0.564 | 5076 | 285216 | 0 |

Android release artifact size:

| Target | Artifact | Size bytes | Threshold bytes |
| --- | --- | ---: | ---: |
| `aarch64-linux-android` | `libr_uniffi.so` | 4279840 | 52428800 |


## Raw-pointer ambient-access redesign: no measurable cost (2026-09)

`bench_eval` comparison, idle M2 Max, pre-redesign (`68b57445`) vs
post (`38c8ba0a`+): allocation, eval, cons, output-capture and RNG
benches all within ±2% (post uniformly slightly faster, inside noise);
the ~2.8s/1000-iteration flatline across allocating benches is GC-cadence
dominated and unchanged. The math micro-benches are warmup-noisy at the
µs scale (34–51µs dnorm/pnorm post vs 29–44µs pre in clean runs) — same
magnitude, no sustained regression. Numbers recorded in the commit that
landed the nightly Miri gates.

## Native profiler coverage

Run the probe on macOS or Linux with the pinned GNU R installation and a
release native runner from the conformance build.

```sh
python3 scripts/profile_workloads.py /path/to/native-r > profile.json
```

The probe verifies the GNU manifest and runs `scripts/profile_oracle.R` to
count GNU samples of native matrix multiplication, sleep and, when available,
waiting for two forked workers. For both engines it separately measures the
same unprofiled control, blocking child process and 640 by 640 matrix product
in a single interpreter and a pair of concurrent interpreter processes.
Each product's first element must agree with a direct dot product and match
the GNU result at 12 significant digits.

All clock durations are in seconds. `process_cpu` covers the interpreter
process, `child_cpu` covers its waited-for children, and `thread_cpu` uses
Linux schedstat when readable. An unavailable thread clock is null.
`matmul_overlap` estimates simultaneous work from wall-clock timestamps.
The Python coordinator's thread and process clocks include launching and
waiting for independent workers. Neither includes CPU used by those
processes. These measurements do not test an in-process parallel BLAS.

The current native runtime reports `capabilities("Rprof")` as false.
Consequently, Rport's clock measurements give no count of delivered or
missed samples. A future sampler should distinguish elapsed waiting from
CPU work, keep worker costs separate, and record the calling frame at
a safe evaluator boundary after a long kernel releases its operands.
Timing results depend on host load and have no pass threshold.
