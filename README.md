<div align="center">

# R.rs

**An embeddable R runtime written in pure Rust.**

Analyze data and draw charts locally on Android, in a browser or in a Rust app. No separate R installation required.

In our [benchmarks](#benchmarks), median time savings were **8% vs native GNU R** and **26% vs webR** in Chromium.

[Watch the 42-second film](https://bernaferrari.github.io/R-rust/film/) · [Try Rove](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Explore the gallery](https://bernaferrari.github.io/R-rust/examples/) · [Android](#rove-for-android) · [Docs](docs/README.md)

</div>

<a id="why-r-on-a-phone"></a>

## Why R on a phone?

I want to ask my phone **“Am I walking more lately?”** and get a chart that shows what changed.

![Illustrative activity report. Saturday averaged 10,361 steps. Over the last four weeks, daily steps rose 21% from 6,579 to 7,957.](docs/screenshots/walking.svg)

R.rs compared two four-week periods in this sample. The daily average went from 6,579 to 7,957 steps, up **21%**. Each square represents a day. Brighter green means more steps.

A local AI agent could use R instead of JavaScript for data analysis and charts. **R.rs can do the calculations on the device.** The app could show you the answer without showing any code or sending your step counts to a server. The [film](promo/README.md) imagines that workflow.

On Android, Kotlin calls the Rust runtime through UniFFI. In a browser, the same runtime runs in a WebAssembly worker. Rust implementations of [BLAS and LAPACK](docs/performance.md#what-the-modules-contain) handle matrix calculations, and [Vello CPU](docs/loess-and-portable-graphics.md) draws plots without a GPU.

<a id="open-a-plot-in-the-editor"></a>

Select a plot to open it in Rove. Change the data and watch the chart update.

<p align="center">
  <a href="https://bernaferrari.github.io/R-rust/editor/?example=waves">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/waves-dark.png">
      <img src="website/public/examples/waves.png" alt="Seasonal swings around a rising trend" width="32%">
    </picture>
  </a>
  <a href="https://bernaferrari.github.io/R-rust/editor/?example=woven-rosette">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/woven-rosette-dark.png">
      <img src="website/public/examples/woven-rosette.png" alt="Heatmap showing how sunlight, water, growth and stress are related" width="32%">
    </picture>
  </a>
  <a href="https://bernaferrari.github.io/R-rust/editor/?example=constellation">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/constellation-dark.png">
      <img src="website/public/examples/constellation.png" alt="Simulated paths fanning out around an expected trend" width="32%">
    </picture>
  </a>
</p>

<a id="rove-and-webr"></a>
<a id="rrs-and-webr"></a>

<a id="benchmarks"></a>

## R.rs vs native GNU R and webR

- **Native** · R.rs was faster on **51 of 83 tasks**. GNU R was faster on 32.
- **Browser** · Full R.rs was faster on **55 of 57 tasks**. The other two tied at the published precision.

We measured each task three times after warmup on an Apple M2 Max. We calculated the percentage of time saved on each task, then took the median.

<details>
<summary><strong>Compare eight tasks side by side</strong></summary>

Times are in milliseconds per call. We underlined the <ins>**faster result**</ins> in each pair, one for native and one for the browser.

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Sort 100,000 numbers | <ins>**1.3828**</ins> | 2.1103 | <ins>**2.43**</ins> | 3.53 |
| Join 1,000 rows to a lookup table | <ins>**0.0548**</ins> | 0.4712 | <ins>**1.40**</ins> | 2.00 |
| Read a 1,000-row CSV | 0.2520 | <ins>**0.2450**</ins> | <ins>**1.10**</ins> | 1.40 |
| Fit a line to 1,000 points | 0.2503 | <ins>**0.2066**</ins> | <ins>**0.86**</ins> | 1.20 |
| Smooth a curve through 1,000 points | <ins>**1.6320**</ins> | 2.6040 | <ins>**6.10**</ins> | 8.10 |
| Find distances between 1,000 points | <ins>**1.6110**</ins> | 7.9142 | <ins>**5.30**</ins> | 17.90 |
| Multiply two 192 × 192 matrices | 0.3940 | <ins>**0.3529**</ins> | <ins>**1.43**</ins> | 2.75 |
| Solve 192 linear equations | 0.4419 | <ins>**0.3309**</ins> | <ins>**1.10**</ins> | 1.25 |

Each time is the median of three runs. We checked every result. The suites ran on different R.rs revisions, and browser timings include communication with the worker. Of the 55 browser wins, 54 exceeded 5%.

</details>

[All 57 side by side](docs/benchmark-comparison.md) · [83 native results](docs/native-benchmarks.csv) · [Browser results](docs/webr-benchmarks.csv) · [Run the benchmarks](docs/performance.md)

### What changes in slim?

The **slim** browser build cuts the compressed core from 10.61 MB to **8.69 MB** (18% smaller). It omits the full base R manual and [six package development tools](docs/runtime-checkpoints.md#browser-analysis-tools). It still fits models, draws plots and exports PNGs and PDFs.

| Browser build | Compressed core | More than 5% faster than webR |
| --- | ---: | ---: |
| R.rs full | 10.61 MB | 54 of 57 |
| R.rs slim | <ins>**8.69 MB**</ins> | <ins>**55 of 57**</ins> |
| webR 0.6.1 | 11.73 MB | Reference |

[Sizes](docs/performance.md#what-the-modules-contain) use the same Brotli settings for each benchmarked Wasm module. They exclude JavaScript, site assets and separate libraries. In a separate check of [a newer build](https://github.com/bernaferrari/R-rust/commit/0d9fe322e), Chromium downloaded **8.79 MB** for slim including its JavaScript loader.

**Choose webR for broader package support.** R.rs includes standard packages and runs some additional packages written entirely in R. It cannot load compiled CRAN extensions. The [browser workbench](apps/workbench/README.md#browser-workbench) can switch to webR for [packages built for it](https://docs.r-wasm.org/webr/latest/packages.html).

<a id="r-workbench-for-android"></a>
<a id="rove-for-android"></a>

## Rove on the web and Android

Rove is an IDE built on R.rs. Run a selection, inspect a table or export a chart. On a phone, drag the divider to give the plot more room.

<p align="center">
  <a href="https://bernaferrari.github.io/R-rust/editor/?example=loess">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/rove-dark.png">
      <img src="docs/screenshots/rove-light.png" alt="Rove in the browser with the editor beside a fitted curve" width="72%">
    </picture>
  </a>
  <a href="https://bernaferrari.github.io/R-rust/android/">
    <img src="docs/screenshots/android-phone.png" alt="Rove on an Android phone with a temperature plot below the editor" width="24%">
  </a>
</p>

<details>
<summary><strong>See the Android tablet layout</strong></summary>

![Android tablet showing the script and console beside the temperature plot](docs/screenshots/android-tablet.png)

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

<a id="compatibility"></a>

## Memory safety and compatibility

The [interpreter core](crates/r-core/src/lib.rs) forbids unsafe Rust. The compiler checks [memory ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html), catching errors such as using a value after it has been freed. The browser build also caps Wasm linear memory at **256 MiB**. Untrusted scripts still need isolation. See the [safety audit and its limits](docs/safe-api-audit.md).

R.rs is experimental. It passed [1,309 curated comparisons with GNU R](docs/conformance.md). Coverage varies by package. Portable builds cannot load arbitrary compiled CRAN binaries. Verify important results against GNU R and only run code you trust.

[Package coverage](docs/compatibility-review.md) · [Graphics](docs/loess-and-portable-graphics.md) · [Contributing](docs/README.md#contributing) · [Source map](docs/upstream-port-map.md)

## License and origins

[GPL-2.0-or-later](LICENSE). R.rs builds on the work of the R Core Team, the R Foundation and R contributors. See [upstream sources and licenses](docs/license-provenance.md).
