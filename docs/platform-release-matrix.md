# Platform Release Matrix

This repository tracks the release gaps with executable checks instead of prose-only status.

## GitHub Workflows

The automated release checks run in three workflows.

| Workflow | Jobs | Notes |
| --- | --- | --- |
| `.github/workflows/ci.yml` | `embedded-r-assets`, `fmt`, `windows-desktop`, `static-audits`, `clippy`, `test`, `workspace-coverage`, `package-integration`, `conformance`, `conformance-coverage`, `integration-parity`, `upstream-parity`, `upstream-coverage`, `wasm`, `web-release` | PR gate. Conformance validates the immutable oracle manifest, builds/restores the exact pinned GNU R trunk oracle (r90451, commit `bac58395`), and runs three-way comparisons against checked-in goldens and the live oracle with `RPORT_REQUIRE_PINNED_ORACLE=1`, then the whole-script differential (`scripts/script_diff_parity.sh`). The generated reports record the actual case counts and outcomes; this table describes the configured checks and does not assert that a particular revision passed. Version-sensitive cases use the pinned oracle; older contributor engines may report expected skips. |
| `.github/workflows/nightly.yml` | `miri`, `miri-memory-allocations`, `miri-owned-evaluation`, `miri-renderplot-evaluation`, `miri-modules`, `miri-collector`, `miri-gc-torture`, `miri-graphics-recording`, `gc-torture`, `oracle-drift` | Nightly: Miri jobs over selected safe/object/evaluation/graphics subsets, a GC-torture differential (`scripts/gc_torture_stress.sh`) that runs stock R and the Rust runner through the same allocation-heavy case under `gctorture(TRUE)`, and informational oracle-drift checks. |
| `.github/workflows/deploy-pages.yml` | `build`, `deploy` | Builds and deploys the website to GitHub Pages. |

The former `parity-gate.yml`, `android-baseline.yml`, and
`desktop-host-smoke.yml` workflows were removed as superseded: their checks
live in `scripts/release_gate.sh` (local signoff) and in the CI jobs above.
CI currently has no `android-package` job; Android APK packaging and device
testing remain separate local/manual release checks.

## Desktop Host

| Tracker | Coverage | Command |
| --- | --- | --- |
| `rport-899` | macOS host parity | `scripts/desktop_host_smoke.sh` (local) |
| `rport-z03` | Windows host parity | `scripts/desktop_host_smoke.sh` (CI and local) |

The Windows CI job checks piped script execution, output and error recovery.


## Android Baseline

| Tracker | Coverage | Command |
| --- | --- | --- |
| `rport-6mk` | Cross-compile baseline/toolchain | `scripts/android_toolchain_check.sh` *(not present in this tree)* |
| `rport-1pc` | JNI/binding generation baseline | `scripts/generate_uniffi_bindings.sh --check` |
| `rport-a0q` | Packaging and smoke validation | `scripts/android_package_smoke.sh` *(not present in this tree)* |
| `rport-dg0.2` | Platform global allowlist ratchet | `scripts/check_android_globals.sh` *(not present in this tree)* |
| `rport-325s` | Upstream C-to-Rust source traceability | `scripts/check_upstream_port_map.sh` |
| `rport-82aj` | Versioned local release artifact bundle | `scripts/package_release_artifacts.sh --check` |
| `rport-mczh`, `rport-flq8` | WASM pure-Rust build surface | `scripts/wasm_toolchain_check.sh` |

### Graphics (Android + WASM)
- Legacy desktop backend modules (X11, Quartz, Windows, Cairo, PicTeX and their native bitmap bridges) have been removed. The runtime uses the same portable devices on native, Android and Wasm hosts. The registered X11 compatibility boundary still reports unavailability and a recoverable error.
- Internal R graphics on Android uses the pure-Rust portable graphics stack in `r-graphics`/`r-graphics-engine` with a headless pixel canvas (no native windowing device).
- UniFFI's `RSession::render(code, width, height)` (`crates/r-uniffi/src/uniffi/session.rs`) uses portable `r-device-android-headless` (`vello_cpu` vector paths/glyphs -> PNG bytes). The `r-runtime` embedding API (`r_runtime::embed::PureSession`) exposes `eval_interactive` and `record_scene`. Bundled DejaVu Sans (plain, bold, oblique, and bold-oblique faces in `crates/r-graphics-engine/assets/`) supplies text on Wasm and hosts without filesystem fonts. `fontdue` supplies layout metrics (`crates/r-graphics-engine/src/font.rs`); `vello_cpu` paints glyph outlines. No GPU initialization is required.
- `scripts/wasm_toolchain_check.sh` checks the supported pure Rust WASM surface: `r-math`, `r-core`, `r-base`, `r-stats`, `r-graphics`, `r-runtime`, `r-graphics-engine`, `r-device-android-headless`, and `r-wasm` on `wasm32-unknown-unknown` with warnings denied.
- WASM includes the interpreter through the `r-wasm` binding over `r-runtime`. CI executes the Node smoke; the Kotlin browser workbench uses a Rust worker by default, with an explicit WebR alternative. See `docs/web-architecture.md`.
- Portable PDF/PostScript output is implemented in pure Rust in `r-graphics` / `r-graphics-engine` (`pdf.rs`, `ps.rs`, following GNU `devPS.c` contracts). Unsupported snapshot/events operations report recoverable errors.

## Acceptance Commands

Run these commands (currently present in `scripts/`) before closing the platform beads:

```bash
scripts/desktop_host_smoke.sh
scripts/wasm_toolchain_check.sh
scripts/generate_uniffi_bindings.sh --check
scripts/check_upstream_port_map.sh
scripts/package_release_artifacts.sh --check
```

The previously listed `scripts/check_android_globals.sh`,
`scripts/android_toolchain_check.sh`, and `scripts/android_package_smoke.sh`
scripts are not present in this tree.
