# Documentation

Start with the contract you need. Current work is tracked in beads; historical
reviews remain available in Git history.

## Use and embed R

- [Android workbench and device setup](../apps/workbench/README.md#build-for-android)
- [Rust session API](../crates/r-runtime)
- [Browser workbench architecture](web-architecture.md)
- [Website and playground](../website/README.md)
- [LOESS, graphics, grid and mathematical labels](loess-and-portable-graphics.md)
- [Runtime architecture](rust-r-port-architecture.md)
- [Pure-Rust foundation plan (dropping C ABI, Fortran & .rds)](pure-rust-foundation-plan.md)

## Compatibility and safety

- [GNU R conformance](conformance.md)
- [Capability evidence inventory](capability-evidence.md)
- [Public API safety boundary](safe-api-audit.md)
- [Runtime hardening assessment](runtime-hardening.md)
- [Adversarial tests](adversarial-testing.md)
- [Environment and process access](runtime-hardening.md#environment-and-process-access)
- [Runtime memory accounting](runtime-memory-accounting.md)
- [Rove and webR in Chromium](performance.md#rove-and-webr-in-chromium)
- [Native R and OpenBLAS](performance.md#native-gnu-r-and-openblas)

## Maintain and release

- [Release checks](release-gate.md)
- [Runtime checkpoints and comparisons](runtime-checkpoints.md)
- [Platform release matrix](platform-release-matrix.md)
- [Artifact packaging](release-packaging.md)
- [License and provenance](license-provenance.md)
- [Upstream source map](upstream-port-map.md)

The `.tsv` inventories beside these documents are inputs to automated checks.
They are maintained data, not disposable reports.

## Contributing

Start with a short R program, the expected result from the [pinned GNU R
revision](../oracle/r-oracle.json) and a regression test. Read the
[contribution instructions](../AGENTS.md) and [architecture](rust-r-port-architecture.md)
before changing runtime behavior. Work is tracked with `bd`.

```sh
scripts/cargo_dev.sh test --workspace
scripts/cargo_dev.sh clippy --workspace --all-targets -- -D warnings
```

To run the strict comparisons, install the pinned oracle and put the
printed binary directory on your path.

```sh
./scripts/install_r_oracle.sh
PATH="/path/to/R/bin:$PATH" ./scripts/conformance_parity.sh --strict
```

The [capability inventory](capability-evidence.md) lists fixtures and
package exports. The [conformance dashboard](conformance.md) records test
results. Regenerate the inventory with `python3 scripts/capability_report.py`
when the fixtures, upstream dispositions or package manifest change.

### Repository map

| Inside the repository | Purpose |
| --- | --- |
| [`crates/r-math`](../crates/r-math) | Standalone distribution, special-function and random-number routines |
| [`crates/r-core`](../crates/r-core) | Object model, generational heap, GC, parser and evaluator |
| [`crates/r-base`](../crates/r-base) | Base R builtins and the primitive registry |
| [`crates/r-stats`](../crates/r-stats) | Statistics builtins: distributions, samplers and the loess/predict modeling chain |
| [`crates/r-graphics`](../crates/r-graphics) | Graphics builtins: plots, axes, colors, devices and `par()` |
| [`crates/r-runtime`](../crates/r-runtime) | Owned host API, session handles and resource limits |
| [`crates/r-wasm`](../crates/r-wasm) | Browser runtime boundary |
| [`crates/r-graphics-engine`](../crates/r-graphics-engine) | Portable graphics and mathematical layout |
| [`website`](../website) | React showcase, editor, examples and local AI |
| [`apps/workbench`](../apps/workbench) | Native Android and Kotlin/Wasm workbench with [setup and usage instructions](../apps/workbench/README.md) |
| [`crates/r-uniffi`](../crates/r-uniffi) | Mobile bindings for R sessions, plots and cancellation |
| [`tests`](../tests) | Differential, conformance and upstream test evidence |
| [`docs`](README.md) | Maintained contracts, verification and release guides |

Build artifacts belong in `target/`. A clean build uses the checked-in
[base R sources](../crates/r-runtime/upstream) and their checksum manifest.
The ignored `r-source/` checkout is optional. CI verifies the inputs with
[`validate_embedded_r_sources.py`](../scripts/validate_embedded_r_sources.py).
