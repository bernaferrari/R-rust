# Upstream conformance re-measurement — ebd78bf6c

**Result: 1266/1285 passing (19 failing).** This is a regression measurement against the clean 1285/1285 checkpoint at `8c786ae53`, not a claim about total GNU R API coverage.

| Surface | Result |
| --- | ---: |
| Full immutable corpus | **1266/1285** |
| Original immutable78 inventory | 1162/1181 |
| Later additions | 104/104 |
| Error cases | 68/68 |
| Timeouts | 4 |
| Unattempted / skips / xfails | 0 / 0 / 0 |

## Movement since 8c786ae53

- 82 commits landed between the clean checkpoint and `ebd78bf6c`.
- Net movement: **-19 passes**; all 19 failures are new because the prior measurement was clean.
- Immutable78 recovery ledger: 166/170 formerly failing baseline cases still pass; regressions overlapping that recovery ledger: normal/393_summary_default_vectors, normal/537_strptime_posixlt_parity, normal/930_qsmirnov, normal/995_rsmirnov.
- No oracle drift, golden mismatch, unattempted case, xfail, or skip was observed.

## Failure families

### 1. Compressed file connections expose container bytes instead of inflating read streams

- Cases: 290_gzfile_roundtrip, 291_bzfile_roundtrip, 292_xzfile_roundtrip
- Category: `wrong_values`; subsystem: connections / gzip,bzip2,xz transparent reads
- Introducing/regression-exposing commit hypothesis: `8c74591de` — High confidence: 8c74591de implemented gzfile/bzfile/xzfile constructors, lazy compressed open, write finalization, and the transparent compressed-file input path in this landing range. All three independent codecs fail in the same shape at current HEAD and passed at 8c786ae53.
- Root cause: A compressed connection opened for reading returns the compressed container prefix (gzip bytes, BZh header, or xz magic) to readLines rather than decoded plain text. The second append/read roundtrip concatenates more compressed bytes rather than decoded lines, so this is a read-side decompression wiring gap rather than a write-codec failure.
- Evidence: Each case prints compressed binary prefixes instead of the golden plain line and emits an incomplete-final-line warning; all three codecs fail identically. GNU output matches golden exactly.

### 2. round() double-evaluates random arguments after its POSIXt probe

- Cases: 899_rwishart, 972_simulate, 995_rsmirnov
- Category: `wrong_values`; subsystem: evaluation / round POSIXt probe and promise memoization
- Introducing/regression-exposing commit hypothesis: `d79fa9114` — High confidence: d79fa9114 added the round() POSIXt class probe at crates/r-base/src/primitives/arithmetic.rs:5073-5077. The probe evaluates the first argument once to test POSIXt inheritance, then eval_matched_args evaluates the same promise again; side-effecting/random arguments therefore execute twice. The Mersenne state itself is correct: an un-nested runif sequence matches GNU byte-for-byte.
- Root cause: Nested round(runif(3), digits) forces the random call twice and returns the second draw batch: a targeted probe prints GNU draws 4..6 instead of 1..3, while assigning x <- runif(3) before round is correct. The same double-force applies to round(rWishart(...)), round(simulate(...)), and round(rsmirnov(...)), so exact-seeded outputs are valid but wrong random values.
- Evidence: rWishart: 4.1016,1.4953,... vs golden 1.6617,1.6403,...; simulate: 0.885,2.1221,... vs 0.9217,2.0647,...; rsmirnov diverges after early entries. A side-effect probe round(f(),0) prints eval twice; floor(f()) and abs(f()) print it once.

### 3. Partial quickselect spins when the final order statistic is requested

- Cases: 468_aggregate_numeric_group_median, 606_line, 613_runmed, 1003_plot_stepfun
- Category: `crashes_timeouts`; subsystem: sorting / psort quickselect and median partial sorting
- Introducing/regression-exposing commit hypothesis: `d52c067a9` — Regression-exposing hypothesis with high confidence: d52c067a9 implemented GNU UseMethod promise forwarding, so sort(x, partial=...) now reaches sort.int/psort instead of being dropped along the previously incomplete forwarding path. The underlying psort endpoint defect is older, but these four cases passed at 8c786ae53 and now hit the exposed path.
- Root cause: median.default uses sort(x, partial=half+0L:1L) for even-length inputs. When partial includes length(x), the quickselect recursion in crates/r-base/src/primitives/order.rs never terminates (for example median(c(1,2)) and sort(c(1,2), partial=1:2) spin). line/runmed aggregate even two-point windows; plot.stepfun reaches the same median lattice.
- Evidence: All four Rust processes exceeded the 300-second deadline with empty normalized output; GNU completed. Targeted probes: median of an even-length vector or any psort request containing the final index spins, while odd-length median cases complete.

### 4. NextMethod forwards originally supplied objects rather than method-local mutations

- Cases: 393_summary_default_vectors
- Category: `printing_differences`; subsystem: S3 dispatch / NextMethod argument lattice
- Introducing/regression-exposing commit hypothesis: `aa8af7176` — High confidence: aa8af7176 rewrote NextMethod forwarding through supplied-argument application. GNU NextMethod sees method-local mutations to the generic argument; the observed duplication is exactly what happens when format.summaryDefault removes NAs locally but NextMethod receives the original object.
- Root cause: format.summaryDefault removes the trailing NAs element from x, calls NextMethod("format"), then appends a character NAs count. Rust formats the pre-removal object and appends the count again, yielding duplicate NAs columns (one decimal 1.0 and one integer 1).
- Evidence: Golden first table has seven columns ending in one integer NAs count; Rust has eight columns with duplicate NAs headers. Manual extraction x[-m] is correct, isolating forwarding rather than negative indexing.

### 5. Exact Wilcoxon path reaches an unwired dpermdist2 native routine

- Cases: 620_wilcox_test
- Category: `missing_features`; subsystem: stats native registry / exact Wilcoxon permutation distribution
- Introducing/regression-exposing commit hypothesis: `a90c07acb` — High confidence: a90c07acb ported the GNU asymptotic/exact Wilcoxon test arrangement in this range. The small exact two-sample case now enters .Call(C_dpermdist2), but the registered stats native routine is declared without an implementation hook.
- Root cause: wilcox.test.default exact p-value evaluation reaches .dwilcox -> .Call(C_dpermdist2). The runtime errors “registered native routine stats::dpermdist2 is not wired” before printing statistic, p-value, or class.
- Evidence: Golden prints statistic 4.5, TRUE, htest; Rust stops with the unwired-native-routine error and exit status 1.

### 6. Implicit one-dimensional tapply arrays cannot be character-subscripted through dimnames

- Cases: 776_reorder
- Category: `wrong_values`; subsystem: indexing / implicit array names versus dimnames
- Introducing/regression-exposing commit hypothesis: `bc36ac800` — High confidence regression-exposing commit: bc36ac800 correctly stopped materializing names/class on one-dimensional tapply arrays. That correct GNU object shape exposed a pre-existing subsetting gap: character indexing looks only at materialized names and does not fall back to dimnames[[1]].
- Root cause: tapply(y,x,mean) now has implicit array class and dimnames but no materialized names attribute, exactly like GNU. scores[levels(x)] should read through the one-dimensional dimnames; Rust returns NA NA NA, so reorder.factor keeps alphabetical levels and emits NA scores.
- Evidence: Targeted probe: scores prints 10.5/1.5/5.5 in both engines, but Rust scores[c("a","b","c")] is NA NA NA while GNU returns the named statistics. Conformance output consequently remains a,b,c with NA scores.

### 7. strptime trailing-input acceptance makes out-of-range %OS prefixes valid

- Cases: 537_strptime_posixlt_parity
- Category: `wrong_values`; subsystem: datetime / strptime %OS scanning
- Introducing/regression-exposing commit hypothesis: `aa739e043` — High confidence: aa739e043 removed rejection of unparsed trailing input. Because the %OS integer scan reads at most two digits, strptime("100", "%OS3") parses the valid prefix “10” and now ignores the final zero instead of rejecting the out-of-range 100-second input.
- Root cause: Trailing input is genuinely legal after a complete directive scan, but numeric field width and range validation must still consume/validate the full numeric token. The new blanket acceptance turns the partial two-digit %OS read into a valid parse.
- Evidence: Only line 7 differs: GNU is.na(strptime("100", "%OS3")$sec) is TRUE; Rust answers FALSE. The adjacent "999" case remains NA in both engines.

### 8. Asymptotic qsmirnov lattice is shifted one grid step

- Cases: 930_qsmirnov
- Category: `wrong_values`; subsystem: stats / Smirnov asymptotic distribution inversion
- Introducing/regression-exposing commit hypothesis: `9225aa06b` — High confidence: 9225aa06b replaced the former asymptotic psmirnov placeholder with the exact/asymptotic dispatcher used by qsmirnov. The first exact=FALSE quantile changed away from GNU while later quantiles still match.
- Root cause: qsmirnov(0.5, c(10,20), exact=FALSE) walks the 1/lcm grid and stops at 0.35 rather than GNU’s 0.30, indicating a lower-tail/inversion or grid boundary error in the new asymptotic probability branch.
- Evidence: Golden values are 0.3, 0.4, 0.366667; Rust prints 0.35, 0.4, 0.366667. Only the first asymptotic inversion differs.

### 9. Zero-argument UseMethod reports missing dispatch object instead of NULL-class dispatch failure

- Cases: 1011_free1way
- Category: `wrong_errors`; subsystem: S3 dispatch / zero-argument UseMethod errors
- Introducing/regression-exposing commit hypothesis: `2b5712fbb` — High confidence: 2b5712fbb implemented zero-argument UseMethod forwarding in this range. The function now reaches a dispatch error, but its wording/class lattice is wrong.
- Root cause: GNU free1way() errors “no applicable method for 'free1way' applied to an object of class "NULL"”; Rust errors “UseMethod has no object to dispatch on”. The following power.free1way.test error matches.
- Evidence: First line is the only divergence; both engines print the same second error line.

### 10. qr character-coercion warning labels the temporary assignment rather than x

- Cases: 575_qr_generic_parity
- Category: `printing_differences`; subsystem: warning call rendering / storage.mode replacement lattice
- Introducing/regression-exposing commit hypothesis: `b7c9252a5` — Medium confidence: b7c9252a5 touched internal-generic method invocation and replacement/coercion semantics in the suspect range. Nested replacement evaluation c2625ac48 is the alternate suspect; either way this is a one-token warning-context regression, while all qr values and later checks match.
- Root cause: The warning produced by storage.mode(x) <- "double" names the object x in GNU. Rust prints storage.mode(`*tmp*`), exposing an internal temporary in the call stack.
- Evidence: Only the warning header differs: “In storage.mode(x) <-” versus “In storage.mode(`*tmp*`) <-”; the remaining qr outputs are byte-identical.

### 11. lm.influence deletion sigma emits a spurious NaN sqrt warning

- Cases: 866_dfbeta
- Category: `wrong_errors`; subsystem: stats / linear-model influence floating-point lattice
- Introducing/regression-exposing commit hypothesis: `a6c83eecc` — High confidence: a6c83eecc ported GNU linear-model influence measures in this range. Numerical outputs still round to golden, but the deletion-sigma arithmetic ordering creates a tiny negative radicand that GNU avoids.
- Root cause: sqrt((sum - res[i,j]^2/(1-hat[i]))/denom) produces NaN for at least one leave-one-out row because of rounding/association differences. The warning is spurious; final dfbeta values match after rounding.
- Evidence: Rust prepends “Warning message: In sqrt(...): NaNs produced”; the value line itself equals golden byte-for-byte.

### 12. GNU symnum replacement requires unimplemented lower.tri

- Cases: 910_symnum
- Category: `missing_features`; subsystem: stats/base matrix helpers / symnum
- Introducing/regression-exposing commit hypothesis: `7f8690895` — High confidence: 7f8690895 replaced the hand-written symnum implementation with GNU’s verbatim implementation, which calls lower.tri(x, diag=...). The runtime does not yet provide lower.tri.
- Root cause: The verbatim GNU symnum implementation is more faithful but depends on the base matrix helper lower.tri. The missing helper causes an immediate controlled error.
- Evidence: Golden prints 1,.,,1; Rust errors “could not find function \"lower.tri\"” from symnum.

## Measurement evidence

- Source commit: `ebd78bf6cbc19c1a3cf4c4929ef1d741d1ac20ea`; corpus sha256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402` (unchanged).
- Oracle: GNU R 4.7.0 development r90451, manifest sha256 `b2400cc9d83720c794199ebe51856bb88a0aa2e38ee8db276c7c27f04473c679`.
- Release build once through `./scripts/cargo_dev.sh`; runner sha256 `eefa38ed6cb9d4a8466d4ea8e49f7f3e2db8253a740c94c41d449a5809df13e1`.
- Parallel pass: 12 workers, 342.407s, canonical results sha256 `2c8c1520e1f33155cbff33f38434be17aa9a8980293cc6b07440ded1969eee23`.
- Serial confirmation: 19 rows, statuses/output hashes identical: `False`, serial results sha256 `22c44f09c1b68624fdeaa526576baf07387ea60a5edab351509f98c95bfb8a0c`.
- Normalizer validation: 1,382 byte-exact targeted/fuzz checks against the checked-in shell pipeline, including BSD sed/awk NUL behavior.
- No runtime source or repository harness files were modified by the measurement lane.

## Reproduction notes

The temporary measurement harness and raw evidence live outside the repository at `/private/tmp/rport-conformance-remeasure-ebd78bf6c-measure/`. The committed JSON row data preserve exit codes, timeouts, raw/normalized sizes and hashes, first differences, and serial-verification status for every case.
