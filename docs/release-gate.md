# Release Gate

`scripts/release_gate.sh` is the local release-candidate proof command. It
collects the checks that matter for the Android-first Rust port into one
repeatable gate with subsystem labels in the output.

## Automated and local checks

[CI](../.github/workflows/ci.yml) checks formatting, strict Clippy, embedded R
sources, the public safe API, Android global declarations, and the scanner's
regression fixtures. It also runs the Windows host smoke test, workspace and
package tests, the checked-in Kotlin binding comparison, Android APK packaging,
the pure-R package corpus, upstream source map, Wasm checks, and the browser release build and tests.
Separate jobs combine the workspace, exact-oracle conformance, and upstream
results. Check each combined result before reporting a complete pass.

The conformance jobs and local release gate use the GNU R revision recorded in
[`oracle/r-oracle.json`](../oracle/r-oracle.json).
[Nightly](../.github/workflows/nightly.yml) runs Miri and garbage-collection
stress tests. Its floating R release and development builds track compatibility
drift separately.

Local signoff also covers the Android toolchain, library size and performance. The full local gate adds
desktop smoke tests, the checked-in Kotlin binding comparison, and Android
Gradle packaging. Run the separate release bundle check below to verify the
files intended for distribution.

## Commands

Run the default release gate.

```bash
scripts/release_gate.sh
```

Include desktop smoke tests, Android packaging and the binding comparison.

```bash
scripts/release_gate.sh --full
```

Add only Android packaging to the default gate.

```bash
scripts/release_gate.sh --android-package
```

For host development without an Android SDK or NDK, skip the Android checks.

```bash
scripts/release_gate.sh --no-android
```

Do not use `--no-android` for release signoff. The default gate includes the
Android mutable-global scanner and an `aarch64-linux-android` cargo check.

For focused debugging, skip the Wasm checks.

```bash
scripts/release_gate.sh --no-wasm
```

Do not use `--no-wasm` for release signoff. The default gate includes the
`wasm32-unknown-unknown` cargo check for the pure Rust WASM crates.

## Matrix

| Area | Default | Full | Command |
| --- | --- | --- | --- |
| Rust formatting | yes | yes | `cargo fmt --check --all` |
| Rust tests | yes | yes | `scripts/cargo_dev.sh test -p r-runtime`, `scripts/cargo_dev.sh test -p r-uniffi` |
| Android global-state scan | yes | yes | `scripts/check_android_globals.sh` through `scripts/android_toolchain_check.sh` |
| Android aarch64 cargo check | yes | yes | `scripts/android_toolchain_check.sh` |
| WASM cargo check | yes | yes | `scripts/wasm_toolchain_check.sh` |
| Android shared library size | yes | yes | `scripts/android_artifact_size.sh --check` |
| Conformance parity | yes | yes | `scripts/conformance_parity.sh --check --strict --report target/release-gate/conformance` |
| Pinned upstream GNU R inventory and slices | yes | yes | `scripts/upstream_core_slices.sh --strict --report target/release-gate/upstream-core-slices` |
| Artifact sanity | yes | yes | JSON/Markdown conformance report validation |
| Stock R performance comparison | yes | yes | `scripts/compare_stock_r_performance.sh --quick --check --strict` |
| Pure-R package corpus | yes | yes | `scripts/pure_r_package_corpus.sh --check` |
| Public safe API audit | yes | yes | `scripts/audit_safe_api.sh` |
| Upstream port map | yes | yes | `scripts/check_upstream_port_map.sh` |
| Git whitespace | yes | yes | `git diff --check` |
| Desktop host smoke | optional | yes | `scripts/desktop_host_smoke.sh` |
| UniFFI binding comparison | optional | yes | `scripts/generate_uniffi_bindings.sh --check` |
| Android Gradle package smoke | optional | yes | `scripts/android_package_smoke.sh --check` |
| Performance report | separate | separate | `scripts/performance_report.sh --quick --check` |
| Strict Clippy | yes | yes | `scripts/cargo_dev.sh clippy --workspace --all-targets -- -D warnings` |
| UniFFI without default features | yes | yes | `scripts/cargo_dev.sh check -p r-uniffi --no-default-features` |

## Prerequisites

- Rust stable toolchain with `cargo`, `rustfmt`, and the Android/WASM targets
- The exact C R oracle installed by `scripts/install_r_oracle.sh`, with its
  printed `bin` directory prepended to `PATH`
- Python 3 for conformance artifact validation
- Android SDK and NDK for the default Android target check. CI uses platform 35,
  NDK 29.0.14206865 and the Rust target `aarch64-linux-android`.
- For APK packaging, run `scripts/cargo_dev.sh install cargo-ndk --version 4.1.2 --locked`.
- Java 17 and Gradle wrapper support for `--full` Android packaging
- The binding script installs the `uniffi-bindgen` version from `Cargo.lock`
  for `--full` if the installed CLI differs

## Warning Policy

The gate runs workspace Clippy with `-D warnings` and checks the app-facing
crates with `scripts/audit_safe_api.sh`. The targeted Rust test runs still
append `-Awarnings` to `RUSTFLAGS`. Use the separate Clippy result to verify
the warning policy.

## Artifacts

The gate writes these reports.

- `target/release-gate/conformance/summary.json`
- `target/release-gate/conformance/summary.md`
- `target/release-gate/upstream-core-slices/summary.md`
- `target/release-gate/upstream-core-slices/upstream-inventory.md`
- `target/release-gate/performance/stock-r/stock-r-performance-summary.md`
- `target/release-gate/pure-r-package-corpus/summary.md`
- `target/release-gate/android-artifacts/android-artifact-size.json`
- `target/release-gate/android-artifacts/android-artifact-size.md`

The JSON report is checked for nonzero total cases and zero failing or
unexpected-passing cases. The Markdown report is the human-readable release
attachment.

The gate checks the upstream source map in `docs/upstream-port-map.tsv`.

See `docs/upstream-port-map.md` for sync-mode definitions and the comparison
workflow.


Run the Android shared library size gate directly.

```bash
scripts/android_artifact_size.sh --check
```

Run the Wasm toolchain check directly.

```bash
scripts/wasm_toolchain_check.sh
```

The default gate already runs a quick comparison against stock R. Run this
separate command for the performance and memory report.

```bash
scripts/performance_report.sh --quick --check
```

Build and verify a local release bundle under `target/release-artifacts`.

```bash
scripts/package_release_artifacts.sh --check
```

To check an existing bundle without rebuilding it, follow the
[release packaging instructions](release-packaging.md#checks).
