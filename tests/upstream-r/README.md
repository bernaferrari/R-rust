# Pinned GNU R Test Corpus

This directory contains the complete 245-file `r-source/tests` tree from the
exact GNU R commit in `oracle/r-oracle.json`, including package fixtures,
expected outputs, binary data, and all 70 top-level `.R`/`.Rin` drivers. The
import is reproducible:

```bash
python3 scripts/import_upstream_r_tests.py --archive /path/to/pinned-r-source.tar.gz
python3 scripts/validate_upstream_r_tests.py
```

`inventory.tsv` binds every vendored file to its SHA-256. `dispositions.tsv`
binds every file to one of three outcomes:

- `pass`: run against the pinned GNU R oracle and require identical normalized
  output from the Rust runtime.
- `xfail`: run both engines, require a current divergence, and fail on XPASS.
- `skip`: do not run yet; an owner bead and a concrete reason are mandatory.

The curated executable slices under `tests/upstream-core` remain the green
tracer bullets while child beads move whole, unedited files from skip to xfail
and then pass. A checked-in vendor file must never be edited by hand; re-import
it from the pinned archive so provenance and checksums remain reviewable.

## Interpreting strict differences across runs

Keep the original engine logs, normalized bytes and strict verdict for every
driver. A varying GNU value explains a difference during triage. It never
changes a failure to a pass, skip or expected failure. Keep the existing
`core-v2:tr-sed-awk-rdiff-proctime` policy. Its process timing rules do
not cover every table with a column named `Time`.

Compare completed runs with the same pinned GNU binary, fixture hashes, locale
and normalization policy. First compare GNU against GNU, then compare GNU
against Rust in the same run. For example, with `a` and `b` set to the
corresponding shard directories from two runs, inspect both diffs.

```sh
case_dir=cases/whole-classes-methods.R
diff -u "$a/$case_dir/gnu-normalize/stdout.log" "$b/$case_dir/gnu-normalize/stdout.log"
diff -u "$a/$case_dir/gnu-normalize/stdout.log" "$a/$case_dir/rust-normalize/stdout.log"
```

Three pinned Linux x86-64 runs at `361a98e0b`, `5d689630b` and `d947ec9e7`
showed the following differences. The line numbers refer to normalized GNU
output at `361a98e0b`. They are evidence for review, never comparison rules.

| Driver | Fields varying across GNU runs | Further Rust differences at `361a98e0b` |
| --- | --- | --- |
| `classes-methods.R` | Environment address on line 34 of 46 | None observed |
| `d-p-q-r-tests.R` | Timing values on lines 3, 6 and 9 of 361 | None observed |
| `demos.R` | Source file environment addresses on lines 154 and 160 | Missing source references and source file entries, different base object and function counts, and different `is.na` output |
| `reg-tests-1b.R` | UTC timestamp on line 293 and current stack usage on line 587 | Connection identity on line 443, stack size and evaluation depth on line 587 |

Review each field separately. In particular, a stable connection identity
deserves investigation even when displayed as a hexadecimal pointer. Keep
`Cstack_info()` tied to the runtime's actual stack budget, measured usage
and evaluation depth. Emulating a GNU process's stack limit or frame counts
would misrepresent the constraints of the Rust and Wasm evaluators. Check
recursive usage separately in `crates/r-base/tests/cstack_info.rs`. The
strict byte comparison still includes every field.
