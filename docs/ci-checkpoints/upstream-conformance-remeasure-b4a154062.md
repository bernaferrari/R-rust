# Upstream conformance re-measurement `b4a154062`

## Headline

| Inventory | Pass | Fail | XFail | XPass | Skip | Timeout | Unattempted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Immutable78 original inventory | 1177 | 4 | 0 | 0 | 0 | 0 | 0 |
| Measured commit inventory | 1280 | 5 | 0 | 0 | 0 | 0 | 0 |
| Later additions only | 103 | 1 | 0 | 0 | 0 | 0 | 0 |

Primary requested tally: **1280/1285**. Original-inventory tally: **1177/1181**. Zero timeouts, zero skips, zero xfails and zero unattempted cases.

**Regression signal:** all 39 failures measured at `c534c4ecd` now pass, but **5 new failures** appeared. All five reproduce serially with unchanged statuses and output hashes.

## Movement since `c534c4ecd`

- Full corpus moved from 1246/1285 to **1280/1285**, a net gain of 34 passes; failures fell from 39 to 5.
- 39/39 previous failures now pass; none still fails.
- 5/5 current failures are new relative to that checkpoint. Four are in the original 1,181-case inventory; `normal/1202_posixlt_difftime` is in the later additions.
- Original inventory moved from 1142/1181 to **1177/1181**; later additions moved from 104/104 to **103/104**.

## Movement since the stale immutable78 checkpoint

- Baseline was 1011/1181 with 170 failures; the same inventory is now 1177/1181 with 4 failures, a net gain of 166 passes.
- **All 170 of the 170 baseline failures now pass; zero still fail.**
- 5 current failures were not in the immutable78 baseline list.

### Previous checkpoint failures now passing

All 39:

- `error/083_parse_error_unexpected_rparen`
- `error/084_parse_error_end_of_input`
- `error/086_pipebind_disabled`
- `error/088_stop_no_location_by_default`
- `normal/036_mean_na`
- `normal/1080_ifelse_var_matrix`
- `normal/1109_valid_object`
- `normal/1116_s4_dput_data`
- `normal/324_posixct_formatting`
- `normal/326_date_posixct_roundtrip`
- `normal/328_date_arithmetic`
- `normal/329_posixct_arithmetic`
- `normal/331_datetime_c_rep`
- `normal/332_datetime_seq`
- `normal/333_difftime_ops`
- `normal/338_ifelse_test_length`
- `normal/367_match_arg_char_expand_edges`
- `normal/394_internal_primitive_dispatch`
- `normal/401_global_env_binding`
- `normal/431_ave_numeric_grouping`
- `normal/522_rle_value_types`
- `normal/525_pipebind_and_slot_messages`
- `normal/531_dpq_vector_recycling`
- `normal/538_print_sprintf_switch_if_parity`
- `normal/540_ascharacter_precision_condition_print_parity`
- `normal/549_nmath_warning_conditions_parity`
- `normal/550_qsignrank_boundaries_parity`
- `normal/688_glob2rx`
- `normal/873_sslogis`
- `normal/874_ssasymp`
- `normal/875_ssmicmen`
- `normal/876_ssgompertz`
- `normal/877_ssbiexp`
- `normal/878_ssasymp_off`
- `normal/879_ssasymp_orig`
- `normal/881_nls_asymptotes`
- `normal/882_nls_closest_x`
- `normal/883_ssweibull`
- `normal/884_ssfpl`

### New failures since `c534c4ecd`

- `normal/1076_simple_true_semantics`
- `normal/1202_posixlt_difftime`
- `normal/158_system_stream_stdout`
- `normal/585_kronecker`
- `normal/586_rle`

## Failure category counts

| Category | Cases |
| --- | ---: |
| wrong_values | 2 |
| wrong_errors | 0 |
| missing_features | 0 |
| printing_differences | 3 |
| crashes_timeouts | 0 |

## Failure families and introducing-commit analysis

| Rank | Cases | Family | Category | Subsystem | Introducing/exposing commit | Bead status |
| ---: | ---: | --- | --- | --- | --- | --- |
| 1 | 2 | Binary-deparse width breaking mistakes tagged `=` arguments for operators | printing_differences | printing / deparse width layout / dput | `94f7c5d8d` | No exact open bead found by bd search for deparse/dput width breaking; the open conformance epics are umbrella tracking rather than a specific child for this family. |
| 2 | 1 | Relabeled POSIXlt conversion trusts stale element gmtoff instead of the target tzone | wrong_values | datetime / POSIXlt conversion and arithmetic | `48d7717ec` | No exact open bead found. rport-g5f5w is an open POSIXlt length/zero-length item but does not track relabeled conversion or difftime instants. |
| 3 | 1 | Language replacement embeds a zero-argument call instead of atomizing it to its symbol | wrong_values | evaluation / language-object replacement / formula objects | `3c888b268` | No exact open bead found by bd search for language replacement or zero-argument call atomization; closed formula/match.call beads do not cover this interaction. |
| 4 | 1 | system(intern=FALSE) child stdout bypasses the post-split console transcript | printing_differences | session output composition / system process streaming | `4c4444bb5` | No exact open bead found by bd search for system stdout streaming. The output-chronology epic rport-jxfp.3.12.6.4 is adjacent but does not name this system/transcript lane defect. |

### 1. Binary-deparse width breaking mistakes tagged `=` arguments for operators

- Cases: `normal/585_kronecker`, `normal/586_rle`
- Root cause: The flattened-token width scanner treats any spaced `=` as a binary operator (crates/r-core/src/print/deparse.rs:656-672) and inserts a binop2buff break once the line reaches the cutoff (lines 794-810). Tagged argument/attribute separators such as `dim =` and `class =` have the same flat spelling but are not binary expressions, so dput output breaks immediately after the tag instead of at GNU's later vector comma or not at all.
- Evidence: 585 breaks after `dim =` (66 columns) where GNU keeps `dim = c(4L,` through 72 columns; 586 breaks after `class =` where GNU keeps `class = "rle"` on the same 76-column line. Serial reruns were byte-identical.
- Commit analysis: Introduced by 94f7c5d8d (`Implement GNU binary deparse width breaking`), which added the spaced-operator scanner and width-break frames. Later 553214167 refined atomic-c frames but did not create the tag/operator ambiguity; both cases passed at c534c4ecd before the scanner existed.

### 2. Relabeled POSIXlt conversion trusts stale element gmtoff instead of the target tzone

- Cases: `normal/1202_posixlt_difftime`
- Root cause: GNU's POSIXlt relabel is shallow: element civil fields, zone abbreviations and gmtoff values remain unchanged while the object tzone becomes the requested zone. The conversion paths in crates/r-base/src/primitives/datetime.rs:94-112 and 1026-1041 instead treat a non-empty element zone/gmtoff as authoritative. A UTC-origin POSIXlt relabeled to Etc/GMT-5 therefore keeps UTC instant values rather than reinterpreting the civil reading five hours earlier.
- Evidence: Pinned GNU converts relabeled epochs as 604782000|691182000|NA and `relabeled - original` as -5|-5|NA hours; Rust converts 604800000|691200000|NA and computes 0|0|NA secs, so the first check raises `identical(as.numeric(result), values) is not TRUE`.
- Commit analysis: Introduced by 48d7717ec (`Implement GNU POSIXlt timezone attribute lattice`). That commit correctly changed relabeling from deep field mutation to GNU's shallow tzone relabel, but its new gmtoff authority lattice did not give the relabeled object tzone precedence over the stale element fields. 6850f4137 only concerns zero-length datetime printing and cannot explain the numeric regression.

### 3. Language replacement embeds a zero-argument call instead of atomizing it to its symbol

- Cases: `normal/1076_simple_true_semantics`
- Root cause: After correct language subsetting, `f1[2]` is the zero-argument language object `y1()` exactly as GNU. The list-backed replacement path in crates/r-base/src/primitives/subassign.rs:1460-1468 sees length one and inserts that language object wholesale. GNU's pairlist replacement atomizes such a zero-argument call when it becomes a call argument, so `f2[[2]]` is the symbol `y1`; Rust leaves a language object and deparse renders `y1() ~ x2`.
- Evidence: Oracle probe: both `f2[2] <- f1[2]` and `f2[2] <- quote(y1())` yield typeof symbol/deparse `y1 ~ x2`; Rust yields typeof language/deparse `y1() ~ x2` for both. The conformance first difference is line 5.
- Commit analysis: Regression-exposing commit 3c888b268 (`Preserve language tags through call subsetting`). Before it, `[` subsetting incorrectly returned a plain one-element list containing symbol y1, accidentally producing the right replacement shape. The commit corrected that subset type to GNU's language object and exposed the pre-existing missing atomization in replacement. The zero-argument deparse surface already existed; a88bd1d8a is not the introducing cause.

### 4. system(intern=FALSE) child stdout bypasses the post-split console transcript

- Cases: `normal/158_system_stream_stdout`
- Root cause: The system primitive appends child stdout directly to the legacy text buffer at crates/r-base/src/primitives/system.rs:629 rather than emitting through IoState. After the output-lane split, eval_full publishes the chronological transcript lane at crates/r-base/src/session.rs:680-684. Because the direct append never enters IoState::emit/emit_bytes, it is absent from transcript even though it remains in the legacy stdout buffer.
- Evidence: `system("printf hi")` prints `hi` under pinned GNU and emits no bytes in the Rust runner transcript; serial reruns were byte-identical.
- Commit analysis: Introduced by 4c4444bb5 (`Implement tools Renctest character copyback`), which split stdout bytes/messages/transcript and changed eval_full to publish the transcript. At bb00e40e7 eval_full still appended the legacy output chunk directly, so this direct system write was visible; the lane split made the bypass observable.

## Every failing case

| Case | Family | Harness failure | First golden/Rust difference |
| --- | --- | --- | --- |
| `normal/1076_simple_true_semantics` | Language replacement embeds a zero-argument call instead of atomizing it to its symbol | rust_output_divergence | line 5: `y1 ~ x2` → `y1() ~ x2` |
| `normal/1202_posixlt_difftime` | Relabeled POSIXlt conversion trusts stale element gmtoff instead of the target tzone | rust_unexpected_exit | line 1: `POSIXlt differences honor the operands' time zones` → `Error in check(relabeled - original, c(-5, -5, NA_real_), "hours") :` |
| `normal/158_system_stream_stdout` | system(intern=FALSE) child stdout bypasses the post-split console transcript | rust_output_divergence | line 1: `hi` → `<missing>` |
| `normal/585_kronecker` | Binary-deparse width breaking mistakes tagged `=` arguments for operators | rust_output_divergence | line 1: `structure(c(0, 1, 0, 2, 1, 0, 2, 0, 0, 3, 0, 4, 3, 0, 4, 0), dim = c(4L,` → `structure(c(0, 1, 0, 2, 1, 0, 2, 0, 0, 3, 0, 4, 3, 0, 4, 0), dim =` |
| `normal/586_rle` | Binary-deparse width breaking mistakes tagged `=` arguments for operators | rust_output_divergence | line 1: `structure(list(lengths = c(2L, 3L, 1L), values = c(1, 2, 3)), class = "rle")` → `structure(list(lengths = c(2L, 3L, 1L), values = c(1, 2, 3)), class =` |

## Measurement evidence

- Measured immutable commit: `b4a154062b92a3fcac444ee6476c297e8e91af48` in a detached clean worktree; concurrent production edits in the primary checkout were not included. Four later commits landed while the measurement was in progress and are explicitly outside this checkpoint.
- Oracle: pinned GNU R 4.7.0 development r90451, source `bac583951b728e97b9786804d3b4081f0fe18df5`; provenance validation passed.
- Corpus SHA-256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402` (unchanged from c534c4ecd); source input SHA-256 `ad3e6dc94027ef5ebd8c99a8ba6ccbeb26e0d396b3e4095eadda411a99aecd91`.
- Release profile (`opt_level=3`, debug assertions off), `LC_CTYPE=en_US.UTF-8`, other locale categories C, strict pinned-oracle policy, 300-second per-process deadline.
- One Cargo release build; runner SHA-256 `584b9b210826e7864ff6bbc2b83143e43ea7b87e491879646b7262f8b4e1fcba`; raw parallel result SHA-256 `47f13595befe3a18b94052cbe5738b71cadcbb4b50e7893e3c060a26ef89d663`.
- The temporary measurement normalizer was checked byte-for-byte against the shell pipeline, including `Calls: ...` traceback deletion; after correcting that harness-only issue the full corpus was rerun end-to-end. No repository harness or production files were changed.
- All 5 failures were rerun serially with one worker; statuses and GNU/Rust output hashes were unchanged (serial result SHA-256 `4192ca08e901284b65504f0dba7e401c585eba4d7763bc0ad72bae8aa59fd861`).
