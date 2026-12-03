# Upstream conformance re-measurement `c534c4ecd`

## Headline

| Inventory | Pass | Fail | XFail | XPass | Skip | Timeout | Unattempted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Immutable78 original inventory | 1142 | 39 | 0 | 0 | 0 | 0 | 0 |
| Current HEAD inventory | 1246 | 39 | 0 | 0 | 0 | 0 | 0 |
| Later additions only | 104 | 0 | 0 | 0 | 0 | 0 | 0 |

Primary requested tally: **1142/1181**. Current full-corpus tally: **1246/1285**. Zero timeouts, zero skips, zero xfails and zero unattempted cases.

## Movement since the stale immutable78 checkpoint

- Baseline was 1011/1181 with 170 failures; the same inventory is now 1142/1181 with 39 failures, a net gain of 131 passes.
- 161 of the 170 baseline failures now pass; 9 still fail; 30 current failures were not in the baseline list.
- All 104 post-baseline corpus additions pass.

### Baseline failures still failing

- `error/088_stop_no_location_by_default`
- `normal/1109_valid_object`
- `normal/1116_s4_dput_data`
- `normal/328_date_arithmetic`
- `normal/329_posixct_arithmetic`
- `normal/331_datetime_c_rep`
- `normal/333_difftime_ops`
- `normal/538_print_sprintf_switch_if_parity`
- `normal/540_ascharacter_precision_condition_print_parity`

## Failure category counts

| Category | Cases |
| --- | ---: |
| wrong_values | 9 |
| wrong_errors | 6 |
| missing_features | 13 |
| printing_differences | 11 |
| crashes_timeouts | 0 |

## Top failure clusters

| Rank | Cases | Family | Category | Subsystem | Bead status |
| ---: | ---: | --- | --- | --- | --- |
| 1 | 11 | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | missing_features | evaluation / language-object subsetting / stats selfStart | No open bead found. Related match.call beads are closed (rport-mc5hj, rport-dat7, rport-ypj7, rport-9upy); this is a regression/new root rather than an already-open item. |
| 2 | 7 | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | printing_differences | printing / datetime S3 methods | Partially already filed: in-progress rport-jxfp.3.12.6.4 mentions the Date/difftime printing lane (baseline cases 328/333). The full POSIXct surface and regressions in 324/326/332 are not separately open. Several closed difftime/POSIX formatting beads exist but do not cover this current print-method regression. |
| 3 | 3 | Vectorized ifelse mishandles scalar complex recycling, empty character branches, and logical-to-character coercion | wrong_values | evaluation / base ifelse type lattice | Regression of closed beads rport-5f3k and rport-xqzq; no open bead found for the current recurrence. |
| 4 | 3 | Real mean of an input containing NA propagates a NaN payload rather than GNU NA | wrong_values | base arithmetic / numeric missingness lattice | No open or closed bead specifically tracking this current mean NA regression was found. |
| 5 | 3 | Parser errors collapse to the runner’s generic unexpected-evaluation failure | wrong_errors | parser / uncaught-error propagation | No open bead found; these three cases were not failures in the immutable78 baseline, so this is a new regression family. |
| 6 | 2 | Condition objects print as ordinary lists because print.condition is absent | printing_differences | printing / condition objects | Baseline cases 538/540 are listed in epic rport-jxfp.3.12.6.16, so the family is already filed at the epic level, but no open child specifically tracks print.condition. |
| 7 | 2 | methods::do_substitute_direct is registered but not wired, so list-containing S4 classes cannot be constructed | missing_features | methods / S4 native registration | No open bead found. The broader native-registration bead rport-wpdk.6 is open but covers nine stats registrations, not this methods routine; this needs a new or explicitly expanded bead. |
| 8 | 2 | qsignrank computes NaN boundaries but does not emit the GNU `NaNs produced` warning | wrong_errors | stats distributions / condition signaling | No open bead found for signrank warning propagation. |
| 9 | 1 | Positive character-vector subsetting treats an NA index as index 1 | wrong_values | vectors / character subsetting and missingness | Regression of closed rport-4o9v (match.arg/char.expand edges). In-progress rport-jxfp.3.12.6.6 concerns canonical NA string bytes/paste and is adjacent but does not describe this indexing sentinel; no exact open bead found. |
| 10 | 1 | .GlobalEnv print leaks its internal name attribute | printing_differences | printing / environments | New/unfiled regression; no open bead found. |

## Remaining single-case families

| Cases | Family | Category | Subsystem |
| ---: | --- | --- | --- |
| 1 | glob2rx drops the backslash before glob character classes | wrong_values | regex / utils glob translation |
| 1 | slot(f, "names") confuses the names attribute with an S4 slot | wrong_errors | methods / S4 slot reflection |
| 1 | dsignrank/dwilcox ignore recycled parameter length and truncate to the x length | wrong_values | stats distributions / dpq vector recycling |
| 1 | Uncaught errors discard stdout already produced by the script | printing_differences | session output composition / error chronology |

## Every failing case

| Case | Family | Harness failure | First golden/Rust difference |
| --- | --- | --- | --- |
| `normal/036_mean_na` | Real mean of an input containing NA propagates a NaN payload rather than GNU NA | rust_output_divergence | line 1: `[1] NA` → `[1] NaN` |
| `normal/1080_ifelse_var_matrix` | Vectorized ifelse mishandles scalar complex recycling, empty character branches, and logical-to-character coercion | rust_output_divergence | line 2: `1,3` → `1,NA` |
| `normal/1109_valid_object` | methods::do_substitute_direct is registered but not wired, so list-containing S4 classes cannot be constructed | rust_unexpected_exit | line 1: `TRUE` → `Error in .Call(C_do_substitute_direct, object, frame) :` |
| `normal/1116_s4_dput_data` | methods::do_substitute_direct is registered but not wired, so list-containing S4 classes cannot be constructed | rust_unexpected_exit | line 1: `new("mp", .Data = list(new("mp1", prec = integer(0), d = integer(0)),` → `Error in .Call(C_do_substitute_direct, object, frame) :` |
| `normal/324_posixct_formatting` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 1: `[1] "2020-02-03 04:05:06 UTC"` → `[1] 1580702706` |
| `normal/326_date_posixct_roundtrip` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 4: `[1] "2020-02-03 UTC"` → `[1] 1580688000` |
| `normal/328_date_arithmetic` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 4: `Time difference of 2 days` → `[1] 2` |
| `normal/329_posixct_arithmetic` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 1: `[1] "2020-02-03 04:06:06 UTC"` → `[1] 1580702766` |
| `normal/331_datetime_c_rep` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 7: `[1] "2020-02-03 UTC" "2020-02-03 UTC"` → `[1] 1580688000 1580688000` |
| `normal/332_datetime_seq` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 5: `[1] "2020-02-03 00:00:00 UTC" "2020-02-03 01:00:00 UTC"` → `[1] 1580688000 1580691600` |
| `normal/333_difftime_ops` | POSIXct and difftime values print as raw numeric vectors because their S3 print methods are absent | rust_output_divergence | line 1: `Time difference of 2 mins` → `[1] 2` |
| `normal/338_ifelse_test_length` | Vectorized ifelse mishandles scalar complex recycling, empty character branches, and logical-to-character coercion | rust_output_divergence | line 9: `[1] "yes" NA` → `[1] "yes" "a"` |
| `normal/367_match_arg_char_expand_edges` | Positive character-vector subsetting treats an NA index as index 1 | rust_output_divergence | line 4: `[1] NA` → `[1] "a"` |
| `normal/394_internal_primitive_dispatch` | Real mean of an input containing NA propagates a NaN payload rather than GNU NA | rust_output_divergence | line 2: `[1] NA` → `[1] NaN` |
| `normal/401_global_env_binding` | .GlobalEnv print leaks its internal name attribute | rust_output_divergence | line 2: `[1] TRUE` → `attr(,"name")` |
| `normal/431_ave_numeric_grouping` | Real mean of an input containing NA propagates a NaN payload rather than GNU NA | rust_output_divergence | line 5: `[1] NA NA NA` → `[1] NaN NaN NaN` |
| `normal/522_rle_value_types` | Vectorized ifelse mishandles scalar complex recycling, empty character branches, and logical-to-character coercion | rust_output_divergence | line 6: `TRUE\|FALSE\|NA\|NA\|FALSE` → `1\|0\|NA\|NA\|0` |
| `normal/525_pipebind_and_slot_messages` | slot(f, "names") confuses the names attribute with an S4 slot | rust_output_divergence | line 13: `slot(f, "names") => ERR: no slot of name "names" for this object of class "Foo"` → `slot(f, "names") => OK: "x"` |
| `normal/531_dpq_vector_recycling` | dsignrank/dwilcox ignore recycled parameter length and truncate to the x length | rust_unexpected_exit | line 1: `dpq recycling ok` → `Error in eq(dsignrank(c(1, 2), n = c(4, 5, 6)), c(0.0625, 0.03125, 0.015625 :` |
| `normal/538_print_sprintf_switch_if_parity` | Condition objects print as ordinary lists because print.condition is absent | rust_output_divergence | line 29: `<simpleError in doTryCatch(return(expr), name, parentenv, handler): x>` → `attr(,"condition")$message` |
| `normal/540_ascharacter_precision_condition_print_parity` | Condition objects print as ordinary lists because print.condition is absent | rust_output_divergence | line 16: `<simpleError in doTryCatch(return(expr), name, parentenv, handler): x>` → `attr(,"condition")$message` |
| `normal/549_nmath_warning_conditions_parity` | qsignrank computes NaN boundaries but does not emit the GNU `NaNs produced` warning | rust_output_divergence | line 26: `Warning message:` → `<missing>` |
| `normal/550_qsignrank_boundaries_parity` | qsignrank computes NaN boundaries but does not emit the GNU `NaNs produced` warning | rust_output_divergence | line 7: `Warning message:` → `[1]   0  10 NaN NaN NaN NaN` |
| `normal/688_glob2rx` | glob2rx drops the backslash before glob character classes | rust_output_divergence | line 5: `^a\[bc]$` → `^a[bc]$` |
| `normal/873_sslogis` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `1.192029,2.086085,3.392436,5,6.607564,7.913915,8.807971,9.350308` → `Error in match.call()[c("Asym", "xmid", "scal")] :` |
| `normal/874_ssasymp` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `3.770194,5.687725,7.01504,7.933809,8.569781,9.010002,9.314723,9.525651` → `Error in match.call()[c("Asym", "R0", "lrc")] :` |
| `normal/875_ssmicmen` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `2.5,4,5.714286,7.272727,8.421053` → `Error in match.call()[c("Vm", "K")] : list subscript out of bounds` |
| `normal/876_ssgompertz` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `6.065307,7.788008,8.824969,9.394131,9.692332,9.844964` → `Error in match.call()[c("Asym", "b2", "b3")] :` |
| `normal/877_ssbiexp` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `1.249513,0.217378,0.054122,0.015299,0.004467,0.001314` → `Error in match.call()[c("A1", "lrc1", "A2", "lrc2")] :` |
| `normal/878_ssasymp_off` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `1.68014,4.240988,6.013608,7.240617,8.089953,8.677865` → `Error in match.call()[c("Asym", "lrc", "c0")] :` |
| `normal/879_ssasymp_orig` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `3.077994,5.208583,6.683378,7.704232,8.410868,8.900002` → `Error in match.call()[c("Asym", "lrc")] : list subscript out of bounds` |
| `normal/881_nls_asymptotes` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `0.1722` → `Error in match.call()[c("Asym", "xmid", "scal")] :` |
| `normal/882_nls_closest_x` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `4` → `Error in match.call()[c("Asym", "xmid", "scal")] :` |
| `normal/883_ssweibull` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `4.462395,8.163386,9.708138,9.977777,9.999189,9.999986` → `Error in match.call()[c("Asym", "Drop", "lrc", "pwr")] :` |
| `normal/884_ssfpl` | Language objects lose argument tags under `[`, breaking selfStart `match.call()` subsetting | rust_unexpected_exit | line 1: `2.072826,2.877477,4.053193,5.5,6.946807,8.122523,8.927174,9.415277` → `Error in match.call()[c("A", "B", "xmid", "scal")] :` |
| `error/083_parse_error_unexpected_rparen` | Parser errors collapse to the runner’s generic unexpected-evaluation failure | rust_error_divergence | line 1: `Error: unexpected ')' in "print(1 + )"` → `Error: unexpected evaluation failure` |
| `error/084_parse_error_end_of_input` | Parser errors collapse to the runner’s generic unexpected-evaluation failure | rust_error_divergence | line 1: `Error: unexpected end of input` → `Error: unexpected evaluation failure` |
| `error/086_pipebind_disabled` | Parser errors collapse to the runner’s generic unexpected-evaluation failure | rust_error_divergence | line 1: `Error: '=>' is disabled; set '_R_USE_PIPEBIND_' envvar to a true value to enable it (<input>:1:8)` → `Error: unexpected evaluation failure` |
| `error/088_stop_no_location_by_default` | Uncaught errors discard stdout already produced by the script | rust_error_divergence | line 1: `[1] 1` → `Error: boom` |

## Measurement evidence

- Measured immutable commit: `c534c4ecd58388d68654c92b8f1f431b7e7f8b8a` in a detached clean worktree; concurrent production edits in the primary checkout were not included.
- Oracle: pinned GNU R 4.7.0 development r90451, source `bac583951b728e97b9786804d3b4081f0fe18df5`.
- Corpus SHA-256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402`; source input SHA-256 `db1c6256b91021e36bc0fc39829b5ad1dd7661e6be938cb40cdae325c07e2d6e`.
- Release profile, `LC_CTYPE=en_US.UTF-8`, other locale categories C, strict pinned-oracle policy, 300-second per-process deadline.
- One Cargo release build; runner SHA-256 `2cfd0a0564d238ef7518cba37318f9f378088a0aa57e7cd0f11592b593892352`; raw parallel result SHA-256 `7716c46c3d0ed086b8a07e2dc5d502248aa2fde6e6661aa9014fd5c1d984d612`.
- All failures were rerun serially with one worker; statuses and GNU/Rust output hashes were unchanged.
