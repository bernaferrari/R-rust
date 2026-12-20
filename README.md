<div align="center">

# R.rs

**An embeddable R runtime written in pure Rust.**

Analyze data and draw charts locally on Android, in a browser or in a Rust app. No separate R installation required.

[Try Rove](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Explore the gallery](https://bernaferrari.github.io/R-rust/examples/) · [Benchmarks](#benchmarks) · [Android](#rove-for-android) · [Docs](docs/README.md)

</div>

<a id="why-r-on-a-phone"></a>

## Why R on a phone?

I want to ask my phone **“Which day do I walk the most?”** and see a calendar. Then I’d ask **“Am I walking more lately?”** and get a trend line.

![Illustrative activity report. Saturday averaged 10,361 steps. Over the last four weeks, daily steps rose 21% from 6,579 to 7,957.](docs/screenshots/walking.svg)

R.rs calculated these averages from 12 weeks of sample data. Each square represents a day. Brighter green means more steps.

As local AI improves, I’d like assistants to have more options than JavaScript. **R.rs can do the analysis behind the scenes.** An app can pass in the data and show you a chart without ever showing you R code.

On Android, Kotlin calls the Rust runtime through UniFFI. In a browser, the same runtime runs in a WebAssembly worker. Rust implementations of [BLAS and LAPACK](docs/performance.md#what-the-modules-contain) handle matrix calculations, and [Vello CPU](docs/loess-and-portable-graphics.md) draws plots without a GPU.

<a id="rove-and-webr"></a>
<a id="rrs-and-webr"></a>

<a id="benchmarks"></a>

## R.rs vs native GNU R and webR

**R.rs was faster on 51 of 83 native tests against GNU R.** In Chromium, the full R.rs build was more than 5% faster than webR on **54 of 57 tests**. The other three were within 5%.

Here are eight tasks from the [57 tested in both environments](docs/benchmark-comparison.md). Times are **milliseconds per call**. Bold marks the faster result in each pair.

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Sort 100,000 numbers | **1.3828** | 2.1103 | **2.43** | 3.53 |
| Join 1,000 rows to a lookup table | **0.0548** | 0.4712 | **1.40** | 2.00 |
| Read a 1,000-row CSV | 0.2520 | **0.2450** | **1.10** | 1.40 |
| Fit a line to 1,000 points | 0.2503 | **0.2066** | **0.86** | 1.20 |
| Smooth a curve through 1,000 points | **1.6320** | 2.6040 | **6.10** | 8.10 |
| Find distances between 1,000 points | **1.6110** | 7.9142 | **5.30** | 17.90 |
| Multiply two 192 × 192 matrices | 0.3940 | **0.3529** | **1.43** | 2.75 |
| Solve 192 linear equations | 0.4419 | **0.3309** | **1.10** | 1.25 |

Each value is the median of three runs after warmup on an Apple M2 Max. We checked the results for every task. The native and browser suites ran separately on different R.rs revisions. Browser timings include communication with the worker.

[All 57 side by side](docs/benchmark-comparison.md) · [83 native results](docs/native-benchmarks.csv) · [Browser results](docs/webr-benchmarks.csv) · [Run the benchmarks](docs/performance.md)

### What changes in slim?

The **slim** browser build cut the compressed download by **18%** in the size comparison by leaving out the full base R manual and [six package development tools](docs/runtime-checkpoints.md#browser-analysis-tools). It still fits models, draws plots and exports PNGs and PDFs.

| Browser build | Compressed core | More than 5% faster than webR |
| --- | ---: | ---: |
| R.rs full | 10.61 MB | 54 of 57 |
| R.rs slim | **8.69 MB** | **55 of 57** |
| webR 0.6.1 | 11.73 MB | Reference |

[Sizes](docs/performance.md#what-the-modules-contain) use the same Brotli settings for each benchmarked Wasm module. They exclude JavaScript, site assets and separate libraries. In a separate check of [a newer build](https://github.com/bernaferrari/R-rust/commit/0d9fe322e), Chromium downloaded **8.79 MB** for slim including its JavaScript loader.

**Choose webR for broader package support.** R.rs includes standard packages and runs some additional packages written entirely in R. It cannot load compiled CRAN extensions. The [browser workbench](apps/workbench/README.md#browser-workbench) can switch to webR for [packages built for it](https://docs.r-wasm.org/webr/latest/packages.html).

<a id="open-a-plot-in-the-editor"></a>
<a id="r-workbench-for-android"></a>
<a id="rove-for-android"></a>

## Rove on the web and Android

Rove is the web and Android IDE built on R.rs. Run a selection, inspect a table or export a chart. On a phone, drag the divider to give the plot more room. On a tablet, keep the editor and the result side by side.

<details>
<summary><strong>See the browser, phone and tablet screenshots</strong></summary>

<a href="https://bernaferrari.github.io/R-rust/editor/?example=loess">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/rove-dark.png">
    <img src="docs/screenshots/rove-light.png" alt="Rove in the browser with editable R code on the left and a fitted LOESS curve on the right" width="100%">
  </picture>
</a>

<p align="center">
  <img src="docs/screenshots/android-phone.png" alt="Android phone showing the temperature script above its line plot" width="24%">
  <img src="docs/screenshots/android-tablet.png" alt="Android tablet showing the script and console beside the temperature plot" width="71%">
</p>

</details>

[Open Rove](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Build for Android](apps/workbench/README.md#build-for-android) · [Controls and shortcuts](apps/workbench/README.md#working-on-android)

## Try it locally

<details>
<summary><strong>Build the website or embed the runtime</strong></summary>

With [Rust and the web build tools](website/README.md#checks-and-production-build) installed, run these commands from the repository root.

```sh
cd website
pnpm install --frozen-lockfile
pnpm build:runtime
pnpm dev
```

For the terminal, run `scripts/cargo_dev.sh run -p r-host-cli` from the repository root.

To embed R.rs, use the [Rust session API](crates/r-runtime/src/embed.rs) to keep data between calls and return typed results to your app.

</details>

## Compatibility

R.rs is experimental. It passed [1,309 curated comparisons with GNU R](docs/conformance.md). Coverage varies by package. Portable builds cannot load arbitrary compiled CRAN binaries. Verify important results against GNU R and only run code you trust.

[Package coverage](docs/compatibility-review.md) · [Graphics](docs/loess-and-portable-graphics.md) · [Contributing](docs/README.md#contributing) · [Source map](docs/upstream-port-map.md)

## License and origins

[GPL-2.0-or-later](LICENSE). R.rs builds on the work of the R Core Team, the R Foundation and R contributors. See [upstream sources and licenses](docs/license-provenance.md).
