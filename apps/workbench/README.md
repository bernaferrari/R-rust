# R Workbench

Write R scripts, explore data and make plots on an Android phone or tablet. The native app runs [R-rust](../../README.md) on the device. The editor, console and object browser share one session.

[Build for Android](#build-for-android) · [Keyboard shortcuts](#keyboard-shortcuts) · [Browser workbench](#browser-workbench) · [Run the web demo](https://bernaferrari.github.io/R-rust/editor/)

<p align="center">
  <img src="../../docs/screenshots/android-phone.png" width="31%" alt="Editor with syntax highlighting and a live temperature plot">
  <img src="../../docs/screenshots/android-history.png" width="31%" alt="Console with the command history sheet open">
  <img src="../../docs/screenshots/android-objects.png" width="31%" alt="Dark mode environment browser with vectors and a data frame">
</p>

## Your first session

1. Tap **Run all** on the starter script. Open **Plots** to see the week's temperatures.
2. In **Console**, enter `mean(temp)`. The seven temperatures average about 22.43. Tap the history icon to bring the command back, change it to `range(temp)` and run it again.
3. Open **Inspect → Objects** and tap `weather` to see the values as a table. On a tablet, choose **Objects** above the right pane.
4. Try `head(mtcars)` in the console. Swipe sideways across the output to read all eleven columns.

![Tablet in landscape showing the temperature script, the mean in the console, and the line plot side by side](../../docs/screenshots/android-tablet.png)

## Working on Android

**Edit and run.** Tap in the script to switch from **Run all** to **Run line** or **Run block**. Running an expression advances to the next line of code. Highlight text to **Run selection**. The editor menu always offers **Run entire script**.

The row above the keyboard includes assignment, pipes and paired delimiters. Type two letters to see suggestions from the environment and help index. Function completions put the cursor inside the parentheses.

**Recall commands.** History opens newest first and offers search for longer lists. Selecting an entry puts it in the input for editing. Choose **Current draft** to return to unfinished input. **Clear** removes the transcript and keeps your history.

**Arrange the panes.** Drag the grip to resize the editor and output. The phone chevron hides or restores output. On a tablet, drag the vertical grip to give plots and tables more space. Both grips support keyboard focus, arrow keys and screen reader range controls.

**Inspect and share.** Expand a plot to zoom, pan, export or share it. With TalkBack, the image announces the zoom level and position, and offers actions for each reachable direction. **Reset plot zoom** recenters the image. Choosing another plot resets zoom to 100%.

**Work with files.** Open a project folder in **Files** to save edits back to the selected location. Import CSV, TSV, text tables, RDS or RData through Android's document picker. Drafts and command history survive restarts. Run the script again to recreate objects in a fresh session. Each object's menu includes **Remove**.

### Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl + Enter | Run the current expression or selection |
| Ctrl + Shift + Enter | Run the entire script |
| Tab | Accept a completion |
| Ctrl + Z / Ctrl + Y | Undo / redo |
| ↑ / ↓ in the console | Recall earlier commands or return to your draft |
| Arrow keys on a focused grip or zoomed plot | Resize the pane or pan the image |

Undo and redo are also in the toolbar or editor menu. The eight most recent open tabs keep bounded undo histories in memory.

## Build for Android

Use an **arm64-v8a device or emulator running Android 9 or later**. Install JDK 17, Android SDK platform 35, the Android NDK, Rust via rustup and `cargo-ndk`. Set `ANDROID_HOME` and `ANDROID_NDK_HOME` to the SDK and NDK directories.

From the repository root, build the app and install it on a connected device.

```bash
rustup target add aarch64-linux-android
cd apps/workbench
./gradlew :app:assembleDebug
./gradlew :app:installDebug
```

The debug APK is at `app/build/outputs/apk/debug/app-debug.apk` under this directory. Gradle builds and packages the native Rust library with the generated Kotlin bindings. The Android package browser supports pure-R packages within the runtime's [compatibility limits](../../docs/conformance.md). Native CRAN extensions are unsupported.

## Browser workbench

For a quick experiment, open the [Rove editor](https://bernaferrari.github.io/R-rust/editor/). The separate Kotlin/Wasm workbench shown below adds script tabs, a console, an environment browser and a paged data viewer.

![Browser workbench with a fuel economy script, regression coefficients in the console and a fitted line through the mtcars observations](../../docs/screenshots/workbench-web.png)

### Reproduce the plot

Open [fuel-economy.R](examples/fuel-economy.R) with **Open**. Choose **Run** to print the coefficients. The fitted slope is about −5.34 miles per gallon for each additional 1,000 lb of vehicle weight in this dataset. **Plot** evaluates the whole script again and adds the result to the gallery. On Android, **Run all** produces the console output and plot together.

**Download** saves the latest plot as SVG. With the Rust backend, the SVG contains a PNG. **Report** downloads the active script and console transcript as HTML.

Scripts and command history stay in browser storage. The default Rust interpreter runs in a worker. **Stop** resets its in-memory session. Select **Use WebR** for a separate runtime with broader package support.

### Run locally

Use JDK 17, Node.js and the [Rust/Wasm prerequisites](../../website/README.md) including `wasm-pack`. From `apps/workbench`, run the development server and open the URL Gradle prints.

```bash
./gradlew :webApp:wasmJsBrowserDevelopmentRun
```

## Tests and development

Run these checks from `apps/workbench`. Browser tests use headless Chrome. Set `CHROME_BIN` if Chrome is outside its usual location.

```bash
./gradlew :workbenchUi:jvmTest :shared:jvmTest :app:testDebugUnitTest
./gradlew :app:lintDebug :workbenchUi:lintDebug
./gradlew :app:connectedDebugAndroidTest  # Requires a connected arm64 device
./gradlew :webApp:wasmJsBrowserTest :webApp:checkWasmProductionBundleSize
```

| Module | Responsibility |
| --- | --- |
| [workbenchUi/commonMain](workbenchUi/src/commonMain) | Shared Compose UI, Material 3 Expressive theme, navigation, editor and panes. [Common tests](workbenchUi/src/commonTest) cover editing and layout. |
| [app](app/src/main/java/com/rstudio/mobile) | Android lifecycle, Rust/UniFFI session, documents, storage, sharing and system integration |
| [shared](shared) | Compose-independent session contract and report renderer |
| [webApp](webApp) | Kotlin/Wasm browser interface and runtime worker |

After a Rust interface change, regenerate and verify the bindings from the repository root.

```bash
scripts/generate_uniffi_bindings.sh --out-dir apps/workbench/app/generated
scripts/generate_uniffi_bindings.sh --check
```

The browser release uses the Kotlin plugin's pinned Binaryen distribution. Gradle verifies the archive and checks separate size budgets for the UI and Rust runtime.

## License and assets

R Workbench follows the repository's [GPL-2.0-or-later license](../../LICENSE). Google Sans Flex ships under the [SIL Open Font License](workbenchUi/src/commonMain/composeResources/files/GoogleSansFlex-OFL.txt). Material Symbols Rounded vectors use [Apache 2.0](workbenchUi/src/commonMain/composeResources/files/MaterialSymbols-Apache-2.0.txt).

[IconWire](https://github.com/bernaferrari/iconwire) generates local Kotlin vectors using [iconwire.toml](iconwire.toml). Preview a symbol with `iconwire import <symbol> --style rounded --dry-run` from this directory. Commit generated vectors so building the app requires no icon CLI.
