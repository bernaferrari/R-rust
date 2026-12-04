# Upstream conformance re-measurement `8c786ae53`

## Headline

| Inventory | Pass | Fail | XFail | XPass | Skip | Timeout | Unattempted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Immutable78 original inventory | 1181 | 0 | 0 | 0 | 0 | 0 | 0 |
| Measured commit inventory | 1285 | 0 | 0 | 0 | 0 | 0 | 0 |
| Later additions only | 104 | 0 | 0 | 0 | 0 | 0 | 0 |

Primary requested tally: **1285/1285 — the corpus is clean**. Original-inventory tally: **1181/1181**. Zero failures, zero timeouts, zero skips, zero xfails and zero unattempted cases.

**Regression signal:** all 5 failures measured at `b4a154062` now pass and **no new failures** appeared across the 31-commit landing burst. The complete corpus was additionally re-run serially with one worker; every case kept its pass status with byte-identical GNU/Rust raw and normalized output hashes and identical exit codes.

## Movement since `b4a154062`

- Full corpus moved from 1280/1285 to **1285/1285**, a net gain of 5 passes; failures fell from 5 to **0**.
- 5/5 previous failures now pass; none still fails.
- **0 new failures** relative to that checkpoint across the 31 landed commits (`b4a154062..8c786ae53`), including the in-flight warning lattice work.
- Original inventory moved from 1177/1181 to **1181/1181**; later additions moved from 103/104 to **104/104**.

### Previous checkpoint failures now passing

All 5, fixed by the named regression-fix commits:

- `normal/585_kronecker` — deparse tagged-`=` width breaks, fixed in `aae548a4c` (Classify binary deparse width breaks structurally)
- `normal/586_rle` — same deparse family, fixed in `aae548a4c`
- `normal/158_system_stream_stdout` — system stdout transcript bypass, fixed in `98efb5e3e` (Stream system stdout through the console transcript)
- `normal/1202_posixlt_difftime` — POSIXlt relabel stale gmtoff, fixed in `8c6c840b4` (Reinterpret POSIXlt civil fields through mktime)
- `normal/1076_simple_true_semantics` — zero-argument call atomization, fixed in `a7320f24f` (Atomize zero-argument calls in single-bracket replacement)

### New failures since `b4a154062`

None.

## Movement since `c534c4ecd`

- Full corpus moved from 1246/1285 to **1285/1285**; all 39 failures of that checkpoint pass, as do the 5 regressions that appeared after it.

## Movement since the stale immutable78 checkpoint

- Baseline was 1011/1181 with 170 failures; the same inventory is now **1181/1181 with 0 failures**, a net gain of 170 passes.
- **All 170 of the 170 baseline failures now pass; zero still fail.**
- No current failure exists outside that baseline list — there are no current failures at all.

## Failure category counts

| Category | Cases |
| --- | ---: |
| wrong_values | 0 |
| wrong_errors | 0 |
| missing_features | 0 |
| printing_differences | 0 |
| crashes_timeouts | 0 |

## Failure families and introducing-commit analysis

None — the corpus is clean. There are no failing cases to classify.

## Every failing case

None.

## Measurement evidence

- Measured immutable commit: `8c786ae53b280256396f077b8318f1481f94eef8` in a detached clean worktree; concurrent production edits in the primary checkout (uncommitted warning-lattice files) were not included.
- Oracle: pinned GNU R 4.7.0 development r90451, source `bac583951b728e97b9786804d3b4081f0fe18df5`; provenance validation passed.
- Corpus SHA-256 `6a2f3748bc08d41cbbcf6162f51d5c2bf65279885c0598541001f0188a939402` (unchanged from b4a154062 and c534c4ecd); source input SHA-256 `0e1eecae038b963adb11d241c3be439474169a89d81a763bfe3477eaecc503b5`.
- Release profile (`opt_level=3`, debug assertions off), `LC_CTYPE=en_US.UTF-8`, other locale categories C, strict pinned-oracle policy, 300-second per-process deadline.
- One Cargo release build (finished in 2m03s); runner SHA-256 `56d275bffa73d682a0fa29ddea7a68099d2ec51f9098c22370192fad8ae8af84`; raw parallel result SHA-256 `65f9ee72ab2b7c3c8ffd629b6acb2f642a4963a4281ab958adccf93ba05e1b3e`.
- The temporary measurement normalizer was checked byte-for-byte against the shell tr/sed/awk pipelines: 91 targeted control-byte inputs × 2 modes (182 checks) plus 600 deep-fuzz inputs × 2 modes (1200 checks), all byte-identical in normal and error modes, including wrapped `Error in` continuation joining, `Calls:` traceback deletion with suffixes, `Execution halted` deletion, and NUL-byte behavior — BSD awk truncates records at the first NUL (C-string storage) and BSD sed matches regexes against the NUL-truncated view while substituting in the original bytes; both behaviors are replicated exactly. No repository harness or production files were changed.
- Negative controls confirmed the harness discriminates: a null-output runner fails cases with non-empty goldens (`rust_output_divergence`), a non-zero-exiting runner fails normal cases (`rust_unexpected_exit`) and fails error cases on output content, while legitimately empty-output cases still pass.
- Oracle reproducibility: GNU R normalized output matched the checked-in goldens byte-for-byte on all 1,285 cases (`golden_matches_gnu` true everywhere); all 68 error cases exited non-zero on both engines and all 1,217 normal cases exited zero on both engines.
- With zero parallel failures there were no failure rows to re-verify; instead the complete 1,285-case corpus was re-run serially with one worker in 340.7 seconds. Every case kept its pass status with byte-identical GNU/Rust raw and normalized output hashes and identical exit codes (serial result SHA-256 `1b7182ec082a10b3ca49a03726ea2040468800bb60b9ac3bfdb517c06841ec52`).
