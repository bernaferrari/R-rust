<div align="center">

# R.rs

**R, reimplemented in pure Rust.**

Run R locally in your browser, on Android or inside a Rust app. No separate R installation required.

[Try Rove](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Explore 18 examples](https://bernaferrari.github.io/R-rust/examples/) · [Android](#rove-for-android) · [Benchmarks](#rrs-and-webr) · [Docs](docs/README.md)

<a href="https://bernaferrari.github.io/R-rust/editor/?example=loess">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/rove-dark.png">
    <img src="docs/screenshots/rove-light.png" alt="Rove in the browser with editable R code on the left and a fitted LOESS curve on the right" width="100%">
  </picture>
</a>

</div>

**Rove** is the web and Android IDE powered by **R.rs**, an experimental R runtime. Fit models, inspect data frames and export plots on your device. In the browser, R.rs runs in a WebAssembly worker.

[Try the curve above](https://bernaferrari.github.io/R-rust/editor/?example=loess). Change `span` from `0.3` to `0.8` and watch the fitted line smooth out.

<a id="r-workbench-for-android"></a>

## Rove for Android

Run a selection, recall a command or inspect a variable in the same R session. Drag the divider on a phone or keep the plot beside your script on a tablet.

<p align="center">
  <img src="docs/screenshots/android-phone.png" alt="Android phone showing the temperature script above its line plot" width="24%">
  <img src="docs/screenshots/android-tablet.png" alt="Android tablet showing the script and console beside the temperature plot" width="71%">
</p>

[Build for Android](apps/workbench/README.md#build-for-android) · [Controls and shortcuts](apps/workbench/README.md#working-on-android) · [Browser workbench](apps/workbench/README.md#browser-workbench)

## Why R on a phone?

I don’t think JavaScript should be the only language an AI assistant can run on a phone. As local models improve, I want to ask “How does a car’s weight relate to fuel economy?” and get a [short R script](apps/workbench/examples/fuel-economy.R) I can check and rerun.

R makes it easy to ask a follow-up. Does the relationship hold after accounting for horsepower? Change `mpg ~ wt` to `mpg ~ wt + hp`. In `mtcars`, the estimated drop per extra 1,000 lb goes from 5.34 to 3.88 mpg.

**Pure Rust makes R easy to embed on Android.** The Kotlin app calls the runtime through UniFFI, so you can run that analysis offline today without a WebView or a separate R installation. Rust [BLAS and LAPACK routines](docs/performance.md#what-the-modules-contain) handle the linear algebra. [Vello CPU](docs/loess-and-portable-graphics.md) renders PNG plots without a GPU.

<a id="rove-and-webr"></a>

## R.rs and webR

**R.rs led on size and speed in our browser tests.** With Brotli compression, the slim R.rs module was **26% smaller** than the webR 0.6.1 core. Slim ran more than 5% faster on **55 of 57** [benchmarks](docs/performance.md#everyday-workloads) and the full build did so on **54 of 57**. All remaining medians were within 5%.

**webR has broader package support.** R.rs includes standard R packages and supports some pure-R packages, but it can’t load native CRAN extensions. Choose **Use WebR for more packages** in the [browser workbench](apps/workbench/README.md#browser-workbench) to run GNU R in WebAssembly and [install packages built for webR](https://docs.r-wasm.org/webr/latest/packages.html), including `Matrix`.

| Measure | R.rs full | R.rs slim | webR |
| --- | ---: | ---: | ---: |
| Wasm (MB) | 10.61 | 8.69 | 11.73 |
| Vector (ms) | 0.43 | 0.41 | 0.45 |
| `lm` (ms) | 0.86 | 0.82 | 1.20 |
| `%*%` (ms) | 1.43 | 1.40 | 2.75 |
| `crossprod` (ms) | 0.73 | 0.73 | 2.25 |
| `solve` (ms) | 1.10 | 1.03 | 1.25 |
| Eigenvalues (ms) | 3.00 | 2.90 | 3.20 |
| `loess` (ms) | 6.10 | 6.00 | 8.10 |

Sizes cover the core Wasm modules with identical Brotli settings. Timings are three-run medians after warmup in Chromium on an Apple M2 Max, with slim built for speed. Both R.rs builds led on all [seven linear fits](docs/performance.md#linear-models). In [15 additional tests](docs/performance.md#data-analysis), both builds led by more than 5% on ten, including `rank()`, `findInterval()` and `scale()`. webR led on four, and short predictions were within 5%.

Both builds had lower median times than webR on all [11 vector and matrix benchmarks](docs/performance.md#vector-and-matrix-operations) in Chromium. For 100,000 integers, `table()` took 0.85 ms in R.rs and 4.65 ms in webR.

**How close is native R.rs to GNU R?** Across [83 native benchmarks](docs/performance.md#native-gnu-r-and-openblas) on the same Mac, R.rs took a median of 1.23× GNU R’s time and was faster on 26. The largest gap over three runs was `tapply()` at 2.68× by median time.

[Browser CSV](docs/webr-benchmarks.csv) · [Run the benchmark](docs/performance.md#rrs-and-webr-in-chromium) · [Native CSV](docs/native-benchmarks.csv) · [What slim omits](website/README.md#smaller-analysis-build)

## Open a plot in the editor

<table>
  <tr>
    <td width="50%" align="center">
      <a href="https://bernaferrari.github.io/R-rust/editor/?example=sunflower">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/sunflower-dark.png">
          <img src="website/public/examples/sunflower.png" alt="Three curves narrow as sample size increases" width="100%">
        </picture><br>
        Sampling distributions
      </a>
    </td>
    <td width="50%" align="center">
      <a href="https://bernaferrari.github.io/R-rust/editor/?example=woven-rosette">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/woven-rosette-dark.png">
          <img src="website/public/examples/woven-rosette.png" alt="A heatmap of sun, water, growth and stress" width="100%">
        </picture><br>
        Correlation matrix
      </a>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <a href="https://bernaferrari.github.io/R-rust/editor/?example=constellation">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/constellation-dark.png">
          <img src="website/public/examples/constellation.png" alt="Seventy simulated paths around an expected trend" width="100%">
        </picture><br>
        Simulated paths
      </a>
    </td>
    <td width="50%" align="center">
      <a href="https://bernaferrari.github.io/R-rust/editor/?example=grid">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="website/public/examples/grid-dark.png">
          <img src="website/public/examples/grid.png" alt="A twelve-week calendar shaded by activity" width="100%">
        </picture><br>
        Calendar with grid
      </a>
    </td>
  </tr>
</table>

## Try it locally

With [Rust and the web build tools](website/README.md#checks-and-production-build) installed, run these commands from the repository root.

```sh
cd website
pnpm install --frozen-lockfile
pnpm build:runtime
pnpm dev
```

For the terminal, run `scripts/cargo_dev.sh run -p r-host-cli` from the repository root.

<details>
<summary><strong>Embed R.rs in a Rust app</strong></summary>

Use [`r-runtime`](crates/r-runtime) to keep a session alive between calls and read a typed result.

```rust
use r_runtime::embed::{PureSession, RValue};

let mut session = PureSession::new();
let result = session.eval("fit <- lm(mpg ~ wt, data = mtcars); coef(fit)[[2]]");
if let RValue::Real(Some(slope)) = result.typed {
    println!("wt slope = {slope:.4}");
}
```

</details>

## Compatibility

R.rs passed [1,309 curated comparisons with GNU R](docs/conformance.md). Coverage varies by package. Portable builds cannot load arbitrary compiled CRAN binaries. Verify important results against GNU R and only run code you trust.

[Package coverage](docs/compatibility-review.md) · [Graphics](docs/loess-and-portable-graphics.md) · [Contributing](docs/README.md#contributing) · [Source map](docs/upstream-port-map.md)

## License and origins

[GPL-2.0-or-later](LICENSE). R.rs builds on the work of the R Core Team, the R Foundation and R contributors. See [upstream sources and licenses](docs/license-provenance.md).
