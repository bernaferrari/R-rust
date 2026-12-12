# Android Runtime Security Policy

The Android embedding is app-owned, session-owned, and pure Rust at the public
boundary. Kotlin and UniFFI callers interact with `RSession`, owned `RValue`
results, cancellation tokens, and PNG bytes; raw `SEXP` values remain inside the
runtime core.

## Files And Paths

- A fresh UniFFI worker starts without host file access. Baked packages
  remain available. Configure trusted, absolute app-private directories
  before using host files. Relative paths start in the app files directory.
- Android hosts configure paths with `configure_android_paths(app_files_dir,
  cache_dir, bundled_library_dir)`.
- The writable package library is always derived as
  `app_files_dir/R/library`.
- `tempdir()` and `tempfile()` use `cache_dir/Rtmp`.
- A bundled package library may be added as a read-only search root after the
  writable user library.
- The configured paths are stored in session state, so separate sessions can use
  different app directories without process-global path state.
- `.libPaths()`, `find.package()`, `library()`, `require()`, `tempdir()`, and
  `tempfile()` resolve through the active session policy.

## Package Loading

- The Android runtime supports pure-R packages from the configured library
  roots.
- Namespace imports, export patterns, S3 registrations, and repeated
  `library()`/`require()` calls are session-local.
- Source-form package data in `data/*.R` is supported by `data()` and by
  `LazyData: true` packages. Explicit `data(..., envir=)` loads into the
  requested environment; source-form lazy data is namespace-local and exposed
  on the attached package environment after `library()`.
- Serialized package data and lazy-load databases (`*.rda`, `*.RData`,
  `Rdata.rdb`, `Rdata.rdx`) are rejected with policy errors until the Rust
  serializer can prove GNU R file-format parity.
- Byte-compiled/lazyload package code databases under `R/*.rdb` or `R/*.rdx`
  are rejected with policy errors. Android-facing packages must ship source
  `R/*.R` files for now.
- Package declarations can select registered Rust adapters such as those
  for `splines` and `nnet`. A `useDynLib()` directive cannot open a host library.
  Registered addresses carry a private identity and an owned declaration.
  Dispatch checks the current provider, interface and fixed argument count
  before invoking the adapter. GNU's `-1` declaration permits variable arity.
  Editing R metadata and serializing an external pointer grant no authority.
- Dynamic host registration and unloading are unsupported. Any future host
  loader would need an explicitly unsafe ABI, trusted signatures and a
  provider lifetime extending through the last callback. An unregistered
  address alone cannot establish a Rust function signature.

## Processes And Shell

- Embedded sessions deny child processes, host working-directory changes,
  and external editors by default. The same restriction applies to
  `source(chdir = TRUE)` on the host filesystem.
- The desktop CLI and trusted script test runners explicitly enable process
  access. Calling `enable_host_process_capabilities()` cannot override Android,
  Wasm, a virtual filesystem, or a configured path policy.
- Virtual sessions can still use `setwd()` inside their own file store.
- Forking and Unix process helpers are outside the Android embedding surface.

## Network

- The current policy does not grant special network privileges. Any network
  access available to R code is limited by the Android app manifest and the
  platform socket APIs.
- Package installation from remote repositories is not part of the shippable
  Android surface yet; packages should be bundled or copied into the app-private
  library root.

## Cancellation And Resources

- Long-running evaluation uses cooperative cancellation through explicit tokens.
  Cancellation is scoped to the evaluation call and restored afterward.
- A new worker starts with the browser budgets of 1,000 evaluation levels,
  15 seconds per evaluation, 64 MiB of arena payloads and 500,000 nodes.
  Output and result delivery each have a 1 MiB budget. Hosts can override the
  evaluation and arena budgets using `set_resource_limits`.
- Cancellation and time checks cover evaluator loops and common Android-facing
  entry points. Native blocking calls should be avoided or wrapped in future
  host-owned policies before they become Android-facing.
- Preemptive CPU quotas are outside the current pure-R runtime and should be
  enforced by the Android host process/thread policy if arbitrary untrusted code
  is accepted.

## Release Gates

- `scripts/android_toolchain_check.sh` cross-checks the Android target and
  mutable-global allowlist.
- `scripts/check_android_globals.sh` rejects new Android-facing mutable process
  globals unless they are intentionally documented.
- `scripts/release_gate.sh` runs formatting, clippy, tests, Android checks,
  conformance parity, safe API audit, and whitespace checks.
