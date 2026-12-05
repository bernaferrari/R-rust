# Upstream conformance re-measurement — f421d2c04

**Result: 1285/1285 passing (0 failing).** Versus the previous `8dd17ff5c` measurement, all 3 itemized failures are fixed — `537_strptime_posixlt_parity`, `588_stack`, and `589_unstack` — and no new failures appeared. All 19 December burst regressions from `ebd78bf6c` also pass. This is an exact pinned-oracle corpus measurement, not a claim about total GNU R API coverage.

| Surface | Result |
| --- | ---: |
| Full immutable corpus | **1285/1285** |
| Original immutable78 inventory | 1181/1181 |
| Later additions | 104/104 |
| Error cases | 68/68 |
| Timeouts | 0 |
| Unattempted / skips / xfails | 0 / 0 / 0 |

## Movement since 8dd17ff5c

- 23 commits landed between `8dd17ff5c` and `f421d2c04` (including the prior checkpoint-only commit).
- Pass tally moved **1282/1285 → 1285/1285**, a net **+3**.
- Previous-checkpoint verification: **3/3 fixed** — `537_strptime_posixlt_parity`, `588_stack`, and `589_unstack`.
- New failures since the prior checkpoint: **0** — none.
- Timeouts: **0** Rust and **0** GNU; oracle/golden mismatches: **0**; unattempted cases, xfails, and skips: **0 / 0 / 0**.

## Previous-checkpoint regression verification (8dd17ff5c)

| Previous case | Failure family | Status at f421d2c04 | Evidence |
| --- | --- | --- | --- |
| `537_strptime_posixlt_parity` | strptime %OS3 | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `588_stack` | stack list indexing | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `589_unstack` | stack list indexing | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |

The `8dd17ff5c` verification count is **3/3 fixed, 0/3 still failing**.

## December burst regression verification (ebd78bf6c)

| Previous case | Failure family | Status at f421d2c04 | Evidence |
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
| `537_strptime_posixlt_parity` | strptime %OS3 | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `930_qsmirnov` | qsmirnov | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `1011_free1way` | free1way UseMethod | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `575_qr_generic_parity` | qr warning attribution | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `866_dfbeta` | dfbeta NaN warning | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |
| `910_symnum` | symnum lower.tri | **FIXED** | fixed — exit 0; normalized output byte-identical to golden/GNU |

The original 19-case burst verification count is **19/19 fixed, 0/19 still failing**.

## Smoke-verified expectation

The user-supplied smoke list is confirmed by the complete measurement (not merely by spot checks):

| Case | Expected | Measured | Evidence |
| --- | --- | --- | --- |
| `537_strptime_posixlt_parity` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `588_stack` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `589_unstack` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `393_summary_default_vectors` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `910_symnum` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `930_qsmirnov` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `1011_free1way` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `290_gzfile_roundtrip` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `468_aggregate_numeric_group_median` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |
| `620_wilcox_test` | pass | **PASS** | exit 0, no timeout; normalized output byte-identical to golden/GNU |

Smoke-list confirmation: **10/10 passing**.

## New failures since 8dd17ff5c

None.

## Current failures and serial reproduction

None. There are no failing cases to itemize. With zero parallel failures there were no failure rows to re-verify; instead the complete 1,285-case corpus was re-run serially with one worker. Every case kept its pass status with byte-identical GNU/Rust raw and normalized output hashes and identical exit codes.

## Timeout serial verification

- Current run timeouts: **0** Rust and **0** GNU.
- Because the parallel pass had zero failures, the harness serially reran the complete 1,285-case corpus in 242.118s; statuses/output hashes identical: `True`.
- The four former psort hangs (`468`, `606`, `613`, `1003`) were additionally rerun serially despite passing in parallel: all four pass with exit 0, no timeout, and stable normalized output hashes (0.856s total).

## Movement since the clean 8c786ae53 checkpoint

- 118 commits landed between the clean checkpoint and `f421d2c04`.
- Net movement is **0 passes** relative to clean `1285/1285`: the corpus is clean again.
- Immutable78 recovery ledger: 170/170 formerly failing baseline cases still pass; overlap with current failures: none.

## Measurement evidence

- Source commit measured: `f421d2c047191ff010f98be3fbf52f6dce412bfe` in the isolated detached worktree `/private/tmp/rport-conformance-remeasure-f421d2c04`; corpus sha256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402` (unchanged).
- Oracle: GNU R 4.7.0 development r90451, manifest sha256 `b2400cc9d83720c794199ebe51856bb88a0aa2e38ee8db276c7c27f04473c679`.
- Release build once through `./scripts/cargo_dev.sh`; runner sha256 `5fd53ffab7f92d4fd39fc1dce8bdb4fcdf2f6ebba043d2a879483acebcff2981`; `libr_runtime` sha256 `8ca89913c62a921470f747ff3a96d8df625bd442cdea8cc59114fe7f07975f48`.
- Parallel pass: 12 workers, 44.005s, canonical results sha256 `889ee19271392135a2ec5d2bac130330406b6e40dc3492348ec42bcdbedc566d`.
- Serial confirmation: 1285 rows, statuses/output hashes identical: `True`, serial results sha256 `889ee19271392135a2ec5d2bac130330406b6e40dc3492348ec42bcdbedc566d`.
- Former-timeout targeted serial verification sha256 `ae4492323c6a7e23cd904c64cf48196dd5e58db036bb7ee9160b640503775356`; all-stable: `True`.
- Normalizer validation: 1,382 byte-exact targeted/fuzz checks against the checked-in shell pipeline, including BSD sed/awk NUL behavior.
- No runtime source or repository harness files were modified by the measurement lane.

## Reproduction notes

The temporary measurement harness and raw evidence live outside the repository at `/private/tmp/rport-conformance-remeasure-f421d2c04-measure/`. The committed JSON row data preserve exit codes, timeouts, raw/normalized sizes and hashes, first differences, serial-verification status, regression-verification status, and new-failure analysis for failing cases; passing rows retain the compact checkpoint representation used by the prior measurement.
