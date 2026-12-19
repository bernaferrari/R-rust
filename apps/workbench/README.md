# R Workbench for Android and Web

Project-first mobile R workbench built with Jetpack Compose Material 3 and the
Rust/UniFFI R runtime.

The filename heads the editor. Tap **Run all** to evaluate the script.
When you place the caret in the code, the same button changes to **Run line**
or **Run block**. It evaluates the expression and steps to the next line of
code. Highlight text to **Run selection**. To run the full script while
editing, choose **Run entire script** from the editor menu. Ctrl+Enter runs
the current expression or selection and Ctrl+Shift+Enter runs the script.

The lower pane shows the console and plots from the same evaluation.
Drag the grip between panes to resize them. On a wide tablet, the editor
and console start with 60% of the available pane space. Drag the vertical
grip left to give plots and tables more room. With a hardware keyboard,
focus either grip and use the arrow keys along its direction of movement.
Screen readers can adjust each grip using its range control.
On a phone, the chevron collapses or restores output. Tap the expand icon for
the full console or to zoom and share a plot.

In the console, tap the history icon beside the run arrow to recall a command.
Commands appear newest first, with search for longer histories. Tap a command
to edit it, then tap the arrow to run it. To return to unfinished input, choose
**Current draft** in history. Up and Down also move through commands and back
to the draft. **Clear** clears the transcript and keeps command history.

The on-screen keyboard adds a row of R keys
including assignment, pipe, and paired delimiters. Type two or more letters
to see completions from the help index and the active environment. Tap a name
or press Tab. Function completions place the cursor inside the parentheses.

Use Ctrl+Z and Ctrl+Y for undo and redo. On touchscreens, these actions
appear in the toolbar when space permits and in the editor menu otherwise.
The last eight open tabs keep bounded edit histories in memory. Draft recovery
restores the script text after the app closes.

On phones, open **Inspect → Objects** to browse the environment. On tablets,
the toolbar beside the editor switches between Data, Plots, Objects,
Packages, Help and Files. Long-press an icon to see its name.
Tap an object to inspect it. A data frame opens as a table. To remove an
object or a user-installed package, open its three-dot menu and choose
**Remove**. Use **Files** to open a folder, import a table or return to a
saved script. After a restart, run the script
to recreate objects in a fresh session.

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

## Project structure

Start UI changes in [workbenchUi/src/commonMain](workbenchUi/src/commonMain).
This Compose Multiplatform library builds for Android and JVM. It owns the
Material Expressive theme, pane layout, navigation, editor, console, plots,
table, environment, files, help, and their UI models. Its editor and layout
tests live in [commonTest](workbenchUi/src/commonTest). The UI fonts are
Google Sans Flex, bundled with their [OFL license](workbenchUi/src/commonMain/composeResources/files/GoogleSansFlex-OFL.txt).

[IconWire](https://github.com/bernaferrari/iconwire) generates local Kotlin
vectors from Material Symbols Rounded under the [Apache 2.0 license](workbenchUi/src/commonMain/composeResources/files/MaterialSymbols-Apache-2.0.txt).
From this directory, run `iconwire import <symbol> --style rounded --dry-run`
to preview a new icon. The [configuration](iconwire.toml) places the generated
files in the shared UI module. Commit the vectors so builds need no icon CLI.

The [Android app](app/src/main/java/com/rstudio/mobile) connects the panes to
the native R session and Android lifecycle, document pickers, sharing, storage,
and system bars. Its package manager and runtime dialog use UniFFI types.
The existing [shared](shared) module stays independent of Compose so the
browser workbench can use the same reporting and session contracts.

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
./gradlew :workbenchUi:jvmTest :app:assembleDebug :app:testDebugUnitTest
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
- **Tablet** uses a resizable editor and console beside a row of six tools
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
