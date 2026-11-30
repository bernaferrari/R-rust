# Android Embedding API Boundary

The Android-facing API is intentionally an owned-value boundary.

- The UniFFI `RSession` is the public Android embedding object used by Kotlin
  and Java callers. It owns one interpreter worker and one per-session runtime.
- `r-runtime` provides the canonical Rust embedding types through
  `r_runtime::embed`; `PureSession` is the underlying single-threaded host
  session consumed by the adapters.
- `r-wasm` exposes the separate browser-oriented `WasmRSession` wrapper; it is
  not the Android API.
- No public Android or embedding method returns an interpreter object handle or
  raw pointer. The retired `SEXP`/`r-embed` layering no longer exists.
- UniFFI `RSession::eval_result()` returns display output plus an owned `RValue`
  as an `EvalResult { output, value }` record for Kotlin/Java callers.
- UniFFI sessions expose `isActive()` and cancellation controls. Each operation
  has a private token; `cancelCurrentOperation()` is retained as a compatibility
  alias for cancelling active operations. Kotlin callers release the object with
  UniFFI's generated `AutoCloseable.close()`, which shuts down the worker through
  Rust `Drop`.
- Android hosts should call `configureAndroidPaths(appFilesDir, cacheDir,
  bundledLibraryDir)` or `configureAndroidRuntime(paths)` before evaluation when
  app-private library and temp paths are known. The configured paths drive
  `.libPaths()`, `find.package()`, `library()`, `require()`, `tempdir()`, and
  `tempfile()` for that session.
- `render(code, width, height)` evaluates R against the portable graphics
  backend and returns a `PlotResult` containing PNG bytes. Base plotting support
  is bounded by the [graphics contracts](loess-and-portable-graphics.md);
  arbitrary ggplot2 and full GNU R graphics compatibility are not established.
  Platform-specific legacy devices are not part of this embedding path.
- UniFFI `eval()` remains as a string-output convenience wrapper.
- Rust hosts using `r_runtime::embed` can pass an explicit `CancellationToken`
  to cancellable evaluation entry points; the token is per evaluation.
- Android hosts can set per-session resource limits for evaluation depth,
  cooperative wall-clock time checks, heap allocation bytes, and live heap node
  count.

Code that crosses into Android, Kotlin, or other FFI callers should convert
immediately into `RValue`, `String`, `Vec<u8>`, or another owned Rust type.
Interpreter `ValueId` handles and heap state remain inside `r-runtime`.

Current `RValue` coverage includes null, logical, integer, real, string, raw,
and complex vectors, lists, metadata/attributes, unsupported values with a type
name, and errors. It is deliberately lossless enough for app inspection without
requiring callers to parse printed R output.

Mutable runtime state should be reached through an active `RSession`. Shared
process state is limited to immutable sentinels/caches and documented platform
fallbacks.

The Android sandbox and package/process policy is documented in
[`android-security-policy.md`](android-security-policy.md).

## Kotlin Shape

```kotlin
val session = RSession()
check(session.isActive())

val paths = androidRuntimePaths(
    appFilesDir.absolutePath,
    cacheDir.absolutePath,
    bundledLibraryDir?.absolutePath,
)
session.configureAndroidRuntime(paths)

val result = session.evalResult("c(1, 2, 3)")
val linePlot = session.render(
    "plot(c(1, 2, 3), c(1, 4, 9), type = \"l\", col = \"blue\", lwd = 2)",
    800u,
    600u,
)
val pointPlot = session.render(
    "plot(c(1, 2, 3), c(3, 1, 2), type = \"p\", col = \"green\", cex = 1.4)",
    800u,
    600u,
)

session.cancelCurrentOperation()
session.close()
```

Errors are typed through `RError`: invalid package names and zero-sized plots
return `InvalidInput`, closed sessions return `SessionClosed`, cancelled
evaluations return `Cancelled`, and R/runtime failures carry an explanatory
string in `EvalError`, `RenderError`, or `InitFailed`. Plot dimensions below
the 32-pixel renderer minimum return an actionable `InvalidInput` error.
