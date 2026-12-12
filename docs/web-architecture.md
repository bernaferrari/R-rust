# Web architecture

Android and the Kotlin/Wasm browser workbench share `RSessionBackend` and the
platform-neutral models in `apps/workbench/shared`. Android uses Rust through
UniFFI. The browser defaults to the Rust interpreter through `r-wasm`; add
`?runtime=webr` to use the separate WebR runtime for broader package support.
The runtime label identifies which engine is executing a script.

The Rust browser path is Kotlin UI → Promise bridge → module Worker →
wasm-bindgen → `WasmRSession` over `r_runtime::embed::PureSession`. Each worker owns one session and queues
requests. Values cross the boundary as owned strings or PNG bytes; no borrowed
interpreter handle or pointer crosses into JavaScript. Checked evaluation rejects errors;
`eval_string` extracts a typed character scalar without parsing printed output.
Plotting runs ordinary R evaluation, including function and S3 dispatch, before
portable numeric `plot.default` draws on the headless device. This is basic
plot support, not complete GNU R graphics or grid compatibility.

Scripts and history persist in browser storage. R objects live in worker
memory. The Rust worker cannot process an interrupt message while synchronously
executing Wasm, so Stop terminates it and reports that the in-memory session was
reset. The next request creates a fresh session. A future shared-memory cancel
flag can preserve the session; the current UI does not promise that behavior.
Package installation is disabled for Rust. WebR remains an explicit alternative,
with its own R engine, packages, SVG devices, and interrupt behavior.

## Build and verification

Install the pinned Rust toolchain, wasm32-unknown-unknown, wasm-pack 0.15.0,
Java 17, Node 24.15 or later and Yarn classic 1.22.22. Then:

```bash
scripts/wasm_m3_smoke.sh
cd apps/workbench
./gradlew --no-daemon :webApp:checkWasmProductionBundleSize
./gradlew :webApp:wasmJsBrowserDevelopmentRun
```

R nonlocal control flow uses ordinary `Result<ValueId, RSignal>` values;
errors, `return`, `break`, and restarts do not unwind through Rust panics.
The runtime therefore builds for wasm32 with the stock precompiled standard
library and the default `panic=abort` behavior. The build script pins
`nightly-2026-08-25` for a reproducible compiler and passes the bounded
256 MiB memory linker flag. It skips wasm-pack's older bundled optimizer,
then processes release assets with checksum-pinned Binaryen 133. Optimization
preserves the input module's declared features; enabling every proposal would
introduce encodings unsupported by current Node/browser engines. Development
and profiling builds retain their original assets. The package includes
`rust-runtime-optimization.json` with exact input/output hashes, sizes, and
the optimizer hash. Cargo compilation settings and execution budgets are
unchanged. Install the pinned toolchain and target before building:

```bash
rustup toolchain install nightly-2026-08-25 --profile minimal --target wasm32-unknown-unknown
```

Unexpected Rust panics still abort the Wasm instance and reset the worker;
they are implementation bugs rather than the R error channel. Ordinary R
errors retain state because they are values, not panics.

Gradle builds `r-wasm` through this script with wasm-pack's web target and includes the generated
module and Wasm asset in the served `rust-runtime/` directory. The release gate
checks the Kotlin UI budget (450 KiB) and the total raw size of the
Rust runtime assets (50 MiB). CI executes Rust Wasm under Node and builds
the production browser bundle.

The Chromium test in `tests/browser/rust-runtime.cjs` exercises the real worker,
UI, errors, nonlocal control flow, plotting, and cancellation/reset.

The Node smoke exercises evaluation, errors, typed strings, continuation
parsing, session isolation, solve/mapply contracts, PNG rendering, binary
filename I/O, anonymous update files, and filename serialization. Independent
pinned GNU fixtures check imported plain/gzip RDS streams and update-file
cursor behavior. `website/tests/wasm-portable-files.spec.ts` exercises these
file contracts through the website's actual module worker in Chromium. These
checks do not establish complete R compatibility.
Filesystem, native extensions, package coverage and graphics remain bounded
by the Rust implementation's capability ledger.

## Session files

The browser session store supports ordinary `readBin`, `writeBin`, `readLines`,
`writeLines`, `saveRDS`, and `readRDS` filename paths. RDS supports plain, gzip,
bzip2 and xz containers through Rust implementations. Gzip preserves GNU's
container metadata and decoded payload; compressed block choices and file
sizes can differ. Exported files can be imported into another session.

User files are limited to 8 MiB per session and 128 entries. Each host upload is limited to 1 MiB.
Bundled R resources do not consume this quota. Replacing or moving one makes it a user file.
Invalid paths or rejected replacements preserve existing stored bytes.
Anonymous `file("")` connections are session-owned, support GNU read/write
cursor modes, and have the same 1 MiB per-file limit. They do not create named
store entries. An enabled browser store never falls back to reading host files.
