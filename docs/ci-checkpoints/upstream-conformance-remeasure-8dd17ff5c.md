# Upstream conformance re-measurement — 8dd17ff5c

**Result: 1282/1285 passing (3 failing).** Versus the previous `ebd78bf6c` measurement, 18 of 19 itemized regressions are fixed and `537_strptime_posixlt_parity` still fails as expected, but two new stack/unstack regressions appeared. This is an exact pinned-oracle corpus measurement, not a claim about total GNU R API coverage.

| Surface | Result |
| --- | ---: |
| Full immutable corpus | **1282/1285** |
| Original immutable78 inventory | 1178/1181 |
| Later additions | 104/104 |
| Error cases | 68/68 |
| Timeouts | 0 |
| Unattempted / skips / xfails | 0 / 0 / 0 |

## Movement since ebd78bf6c

- 13 commits landed between `ebd78bf6c` and `8dd17ff5c` (including the prior checkpoint-only commit).
- Pass tally moved **1266/1285 → 1282/1285**, a net **+16**: 18 prior failures fixed, offset by 2 new failures.
- Previous regression verification: **18/19 fixed**; the sole expected carry-over is `537_strptime_posixlt_parity` (`%OS3`, deferred to the datetime lane).
- New failures since the prior checkpoint: **2** — `588_stack` and `589_unstack`, both with the same list-indexing error signature.
- No timeout, oracle drift, golden mismatch, unattempted case, xfail, or skip was observed.

## Previous-regression verification

| Previous case | Failure family | Status at 8dd17ff5c | Evidence |
| --- | --- | --- | --- |
| `290_gzfile_roundtrip` | compressed connections | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `291_bzfile_roundtrip` | compressed connections | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `292_xzfile_roundtrip` | compressed connections | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `899_rwishart` | round double-eval | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `972_simulate` | round double-eval | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `995_rsmirnov` | round double-eval | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `468_aggregate_numeric_group_median` | psort timeout | **FIXED** | fixed — exit 0, no timeout; targeted serial rerun stable and byte-identical |
| `606_line` | psort timeout | **FIXED** | fixed — exit 0, no timeout; targeted serial rerun stable and byte-identical |
| `613_runmed` | psort timeout | **FIXED** | fixed — exit 0, no timeout; targeted serial rerun stable and byte-identical |
| `1003_plot_stepfun` | psort timeout | **FIXED** | fixed — exit 0, no timeout; targeted serial rerun stable and byte-identical |
| `393_summary_default_vectors` | summary NextMethod | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `620_wilcox_test` | wilcox exact | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `776_reorder` | reorder dimnames indexing | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `537_strptime_posixlt_parity` | strptime %OS3 | **STILL FAILING** | still failing — line 7: expected `TRUE`, got `FALSE` |
| `930_qsmirnov` | qsmirnov | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `1011_free1way` | free1way UseMethod | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `575_qr_generic_parity` | qr warning attribution | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `866_dfbeta` | dfbeta NaN warning | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `910_symnum` | symnum lower.tri | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |

The verification count is **18/19 fixed, 1/19 still failing**. The strptime failure is the expected deferral; none of the other 18 itemized regressions reproduces.

## New failures since ebd78bf6c

| Case | Diff signature | Bisect note |
| --- | --- | --- |
| `588_stack` | Rust exits 1 before values: expected first line `1,2,3,4`; actual `Error in x[, keep, drop = FALSE] : incorrect number of dimensions` | High confidence `3e9fae9f3`: it is the only commit in the range touching `crates/r-base/src/assets/rlevel/utils/frametools.R`, and its diff introduces the exact erroring two-dimensional indexing expression. Parent `2aa4e7239` handled plain lists without `x[, keep]`; no rebuild bisect was needed for this file-history-certain attribution. |
| `589_unstack` | Rust exits 1 before values: expected first line `1,2`; actual same error through `unstack -> stack -> x[,` | Same `3e9fae9f3` attribution. `unstack(stack(list(...)))` fails inside the shared broken `stack` path before unstack logic runs. |

### Root cause of the new stack/unstack regression

`3e9fae9f3` merged GNU `stack.data.frame` column filtering into the plain-list path. GNU distinguishes those paths: `stack.default` uses one-dimensional `x[keep]` after list coercion, while only `stack.data.frame` uses `x[, keep, drop = FALSE]`. The current implementation applies the data.frame form to `list(a = 1:2, b = 3:4)`, so two-dimensional `[` raises “incorrect number of dimensions” before `values`/`ind` are constructed. This is a measurement finding only; no source fix was attempted in this lane.

## Remaining carried-over failure

### strptime trailing-input acceptance makes out-of-range %OS prefixes valid

- Case: `537_strptime_posixlt_parity`
- Category: `wrong_values`; subsystem: datetime / `strptime` `%OS` scanning
- Signature: only line 7 differs — GNU `is.na(strptime("100", "%OS3")$sec)` is `TRUE`; Rust answers `FALSE`. Adjacent `"999"` remains `NA` in both engines.
- Disposition: unchanged from `ebd78bf6c` and expected to remain open here because it is deferred to the datetime lane.

## Timeout serial verification

- Current run timeouts: **0** (Rust and GNU).
- The harness serially reran all 3 current failure rows in 0.534s; statuses, exit codes, timeout flags, sizes, and raw/normalized hashes were identical.
- The four former psort hangs (`468`, `606`, `613`, `1003`) were additionally rerun serially despite passing in parallel: all four pass with exit 0, no timeout, and stable normalized output hashes (0.763s total).

## Movement since the clean 8c786ae53 checkpoint

- 95 commits landed between the clean checkpoint and `8dd17ff5c`.
- Net movement remains **-3 passes** relative to clean `1285/1285`: the carried-over strptime defect plus the two new stack/unstack regressions.
- Immutable78 recovery ledger: 169/170 formerly failing baseline cases still pass; overlap with current failures: normal/537_strptime_posixlt_parity.

## Measurement evidence

- Source commit measured: `8dd17ff5ca35732d1f69356fd6471ab846bbdb24` in the isolated detached worktree `/private/tmp/rport-conformance-remeasure-8dd17ff5c`; corpus sha256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402` (unchanged).
- Oracle: GNU R 4.7.0 development r90451, manifest sha256 `b2400cc9d83720c794199ebe51856bb88a0aa2e38ee8db276c7c27f04473c679`.
- Release build once through `./scripts/cargo_dev.sh`; runner sha256 `a1e034dbf0003d9cae9df9b17040b733c959ac566b1d90c22315e5b330b848f5`; `libr_runtime` sha256 `7fd39630ab9d21e883bc8633a6b37a7cd099626598c72e422e1321eb56cf86dd`.
- Parallel pass: 12 workers, 34.101s, canonical results sha256 `ded3162b572abdedd06190732187e6a6146de3c20daa2b90221d5f02ede0ffc7`.
- Serial confirmation: 3 rows, statuses/output hashes identical: `True`, serial results sha256 `d25f63bce489331d96295c072d55e21991919620b350989118fb26357ffea8ac`.
- Former-timeout targeted serial verification sha256 `ae4492323c6a7e23cd904c64cf48196dd5e58db036bb7ee9160b640503775356`; all-stable: `True`.
- Normalizer validation: 1,382 byte-exact targeted/fuzz checks against the checked-in shell pipeline, including BSD sed/awk NUL behavior.
- No runtime source or repository harness files were modified by the measurement lane.

## Reproduction notes

The temporary measurement harness and raw evidence live outside the repository at `/private/tmp/rport-conformance-remeasure-8dd17ff5c-measure/`. The committed JSON row data preserve exit codes, timeouts, raw/normalized sizes and hashes, first differences, serial-verification status, regression-verification status, and new-failure bisect notes for every case.
