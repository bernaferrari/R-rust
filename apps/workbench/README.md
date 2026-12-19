# R Workbench for Android and Web

Project-first mobile R workbench built with Jetpack Compose Material 3 and the
Rust/UniFFI R runtime.

On a phone, **Run all** evaluates the current script. **Run line** evaluates
the line at the caret and steps to the next line of code, or **Run selection** evaluates highlighted text.
The lower pane shows console output and any plot from that same evaluation.
Tap the expand icon to open the full console or zoom and share the plot.
Collapse the pane for more room. The on-screen keyboard adds a row of R keys
including assignment, pipe, and paired delimiters.

Open **Inspect → Environment** to browse objects. Opening a data frame takes
you to its table. Use **Files** to open a folder, import a table or return to
a saved script. The editor restores drafts after a restart. Run the script to
recreate objects in a fresh session.

The workbench contract and report renderer are shared through the KMP `shared`
module. Android keeps the native Rust/UniFFI session; `webApp` is a Kotlin/Wasm
browser target behind the same `RSessionBackend` boundary.

## Features Implemented

✅ **Script Editor** with selection/current-line/full-file execution and hardware-keyboard shortcuts
✅ **Interactive Console** with command history, cancellation, ANSI output, and typed results
✅ **Plot History** backed by Rust-rendered PNG plots with zoom, reset, export, and Android sharing
✅ **Environment Browser** with search and object-to-data-viewer inspection
✅ **Data Import** for CSV, TSV, text tables, RDS, and RData through Android's document picker
✅ **Project Folders** through Android's Storage Access Framework with persistent access and write-back
✅ **Recoverable Drafts** and restored project working directories after process recreation
✅ **Package Browser** for installed pure-R packages
✅ **Help / Documentation Viewer**
✅ Four-destination phone navigation and an adaptive tablet IDE workspace
✅ Full keyboard support and shortcuts
✅ Material 3 design system
✅ Dark/Light theme support
✅ Touch optimized interactions

## Project Structure

```
app/src/main/java/com/rstudio/mobile/
├── MainActivity.kt          # Entry point
├── ui/
│   ├── RStudioApp.kt        # Adaptive workbench shell
│   └── Theme.kt             # Material 3 theme
├── components/
│   ├── ScriptEditor.kt      # R code editor
│   ├── ConsoleView.kt       # Console output
│   ├── PlotView.kt          # Plot renderer with zoom
│   ├── EnvironmentBrowser.kt
│   ├── FileBrowser.kt       # SAF-backed project files
│   ├── PackageBrowser.kt
│   └── HelpViewer.kt
└── util/
    ├── RSyntaxHighlighter.kt
    └── AnsiParser.kt
```

## Building

For Android use JDK 17, the Android SDK with platform 35, an Android NDK,
`cargo-ndk`, and the Rust `aarch64-linux-android` target. Set `ANDROID_HOME`
and `ANDROID_NDK_HOME` to the SDK and NDK directories. The APK targets
arm64-v8a devices running Android 9 or later. From the repository root,
verify the generated Kotlin interface with
`scripts/generate_uniffi_bindings.sh --check`. After a Rust interface change,
run `scripts/generate_uniffi_bindings.sh --out-dir apps/workbench/app/generated`.

```bash
cd apps/workbench
./gradlew :app:assembleDebug :app:testDebugUnitTest
./gradlew :app:connectedDebugAndroidTest  # with an arm64 device or emulator

# Verify the shared/browser Wasm target
../../scripts/web_toolchain_check.sh
```

For a browser development server:

```bash
./gradlew :webApp:wasmJsBrowserDevelopmentRun
```

The release build uses the Binaryen version pinned by the Kotlin plugin. Its
GitHub release repository is declared explicitly in `settings.gradle.kts`, and
Gradle verifies the distribution archive against the checked-in SHA-256
metadata. Build the optimized assets and enforce the JavaScript/Wasm budgets
with:

```bash
./gradlew :webApp:checkWasmProductionBundleSize
```

The Kotlin browser workbench builds the WASM runtime directly.

## Layout Behaviour

- **Phone:** Editor, Console, Inspect, and Files destinations in a bottom navigation bar
- **Tablet:** Editor + console on the left and inspect/files panes on the right
- The primary Run/Stop action remains available in the app bar
- 48dp minimum touch targets for all interactive elements
- Proper keyboard insets handling
- Edge-to-edge display support

## Navigating a zoomed plot

Choose **Zoom in on plot** until part of the image extends past the viewport.
Drag the plot to explore it, or focus the image with Tab and use the arrow
keys. Directions always refer to the physical axes, including in RTL layouts.
With TalkBack, focus the image and open its actions menu to move toward
an offscreen edge. The image reports the zoom level and the position along
each scrollable axis. At an edge the corresponding action disappears.
**Reset plot zoom** recenters the image. Selecting another plot starts at 100%.

## Current Runtime Scope

Gradle builds the Rust runtime through `cargo-ndk` and packages the generated
Kotlin UniFFI binding and arm64-v8a `libr_uniffi.so`. Gradle checks that the library exists before packaging. Native CRAN extensions and arbitrary package
installation remain outside the supported scope; the package browser describes
the current pure-R package policy explicitly.

The web target defaults to the Rust R runtime in a WebAssembly worker through the shared
`RSessionBackend`. The workbench supports multi-document scripts, local script
and CSV/TSV opening, browser-persisted drafts and command history, selection or
whole-file execution, console evaluation, environment inspection, paged data
viewing, package listing/loading/installation, topic search, SVG plot rendering,
and HTML report/download actions. Android continues using the native
Rust/UniFFI session.

## License

MIT
