<div align="center">

# Rove

**Run R in your browser, on Android, or inside a Rust application.**

[Open the editor](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Explore examples](https://bernaferrari.github.io/R-rust/examples/) · [Build for Android](apps/workbench/README.md#build-for-android) · [Embed R](crates/r-runtime) · [Compatibility](docs/conformance.md)

<a href="https://bernaferrari.github.io/R-rust/editor/?example=loess">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/rove-dark.png">
    <img src="docs/screenshots/rove-light.png" alt="Rove in the browser with editable R code on the left and a fitted LOESS curve on the right" width="100%">
  </picture>
</a>

</div>

**Rove** runs on **R-rust**, an experimental Rust implementation of GNU R. The browser editor runs your code locally in a WebAssembly worker. Try changing `span` in [Find the signal](https://bernaferrari.github.io/R-rust/editor/?example=loess) to see how much of the noise the curve follows.

The interpreter, numerical routines and graphics run without a separate R installation. R-rust uses **faer** for linear algebra and **Vello** for portable graphics. Check [compatibility](docs/conformance.md) before moving an existing analysis, especially if it depends on compiled CRAN packages.

## R Workbench for Android

Edit a script, run a selection, and inspect its results in the same native R session. On a phone, drag the divider to give code or output more room. On a tablet, keep the plot or data table in view while you work in the editor and console.

<p align="center">
  <img src="docs/screenshots/android-phone.png" alt="Android phone showing the temperature script above its line plot" width="24%">
  <img src="docs/screenshots/android-tablet.png" alt="Android tablet showing the script and console beside the temperature plot" width="71%">
</p>

[Build for Android](apps/workbench/README.md#build-for-android) · [Phone controls and shortcuts](apps/workbench/README.md#working-on-android) · [Browser workbench](apps/workbench/README.md#browser-workbench)

## Try the browser example

```r
set.seed(42)
x <- seq(0, 10, length.out = 80)
y <- sin(x) + rnorm(80, sd = 0.22)
fit <- loess(y ~ x, span = 0.3)

plot(x, y, pch = 16, cex = 0.7,
     col = "#a8b6ae", xlab = "Time", ylab = "Signal",
     main = "A little less noise")
lines(x, predict(fit), col = "#cc5636", lwd = 3)
```

## Embed R in Rust

Use [`r-runtime`](crates/r-runtime) to keep a session alive across calls and read the result as a typed value.

```rust
use r_runtime::embed::{PureSession, RValue};

let mut session = PureSession::new();
let result = session.eval("fit <- lm(mpg ~ wt, data = mtcars); coef(fit)[[2]]");
if let RValue::Real(Some(slope)) = result.typed {
    println!("wt slope = {slope:.4}");
}
```

## More examples

The [gallery](https://bernaferrari.github.io/R-rust/examples/) includes simulations, statistics, graphics and data analysis. Open an example to edit the code and download the resulting plot.

<table>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="website/public/examples/sunflower-dark.png"><img src="website/public/examples/sunflower.png" alt="Simulated sample means approaching a bell curve"></picture><br><a href="https://bernaferrari.github.io/R-rust/editor/?example=sunflower"><strong>Watch averages settle</strong></a><br>Simulate the central limit theorem with skewed data.</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="website/public/examples/grid-dark.png"><img src="website/public/examples/grid.png" alt="A calendar composed with R grid viewports"></picture><br><a href="https://bernaferrari.github.io/R-rust/editor/?example=grid"><strong>Find your rhythm</strong></a><br>Draw a twelve-week calendar with <code>grid</code>.</td>
</tr>
</table>

## Take R with you

| Where | What you can build | Start here |
| --- | --- | --- |
| **Browser** | A WebAssembly editor, local analysis and PNG plots, running in a worker | [Website setup](website/README.md) |
| **Rust** | An embedded interpreter with owned values and session-scoped handles | [r-runtime](crates/r-runtime) |
| **Android** | A native IDE with project folders, an interactive console, tables and plots | [Android guide](apps/workbench/README.md) |
| **Mobile bindings** | Kotlin and Swift integrations through UniFFI bindings | [r-uniffi](crates/r-uniffi) |
| **Local AI** | An Ollama model drafts R code for you to review and run locally | [Runnable AI demo](website/README.md) |
| **Graphics** | Portable CPU rendering and optional GPU canvas/window presentation APIs | [Vello GPU](crates/r-device-vello-gpu/README.md) |
| **Numerics** | Distribution and special-function routines without the interpreter | [Standalone r-math](crates/r-math) |

### Choosing a browser runtime

Rove uses R-rust by default. It embeds directly in Rust applications and exposes limits for memory, execution time and returned values. The [browser workbench](apps/workbench/README.md#browser-workbench) also offers [webR](https://docs.r-wasm.org/webr/latest/), which compiles GNU R to WebAssembly and supports a broader range of packages.

## Try it locally

Install the prerequisites in the [website setup guide](website/README.md), then start the development server.

```bash
git clone https://github.com/bernaferrari/R-rust.git
cd R-rust/website
pnpm install --frozen-lockfile
pnpm build:runtime
pnpm dev
```

Open the printed local URL. Use `/editor/` for the editor or `/examples/` for the gallery.

To start an interactive R session in your terminal, run this from the repository root.

```bash
scripts/cargo_dev.sh run -p r-host-cli
```

The repository pins Rust in [rust-toolchain.toml](rust-toolchain.toml) and dependencies in [Cargo.lock](Cargo.lock). The default numerical backend needs no Fortran compiler or system BLAS/LAPACK installation.

## What works—and what is still growing

The implemented surface covers the parser, evaluator, S3/S4 dispatch, full GNU R v12 bytecode compiler and 129-opcode `bcEval` VM, PCRE2 and TRE regular expressions, vectors/factors/data frames, base and statistics modeling (`lm`, `glm`, `aov`, `nls`, `arima`, `loess`, distributions, seeded RNGs), and portable plots (`graphics`, `grDevices`, plotmath, and core `grid`).

### Compatibility at a glance (vs pinned GNU R 4.7.0 r90451)

Every number below is measured directly against the pinned GNU R oracle ([`bac583951b`](oracle/r-oracle.json)) rather than estimated:

| Metric | Measured | Notes |
| --- | ---: | --- |
| Exact-oracle conformance suite | **1,309 / 1,309 (100%)** | `0` failed, `0` xfail, `0` skipped (`scripts/conformance_parity.sh --strict`) |
| Curated upstream GNU R slices | **15 / 15 (100%)** | Byte-exact (`scripts/upstream_core_slices.sh --suite curated --strict`) |
| Whole-script diff parity | **10 / 10 (100%)** | `scripts/script_diff_parity.sh --check` |
| GNU R v12 bytecode opcodes | **129 / 129 (100%)** | Full `compiler` lowering and `bcEval` VM |
| Default 7 packages' exports | **2,802 / 2,816 (99.5%)** | **100%** of `stats`, `graphics`, `grDevices`, `utils`, `datasets`, `methods`; `base`: **99.0%** (only 14 host-only C-DLL/socket/FIFO/curl/zstd symbols omitted) |
| All 13 standard packages' exports | **3,281 / 3,295 (99.6%)** | **100%** on **12 / 13** packages (incl. `grid` 249/249, `parallel` 38/38, `splines`, `stats4`, `compiler`, `tools`); `base` **99.0%** |
| Unmodified upstream `tests/*.R` | **51 / 70 enabled** | **35 pass** (byte-exact) + **16 xfail** (all exiting `0`, incl. `PCRE.R`, `lapack.R`, `reg-S4-examples.R`, and `reg-tests-2.R`); `reg-translation.R` also exits `0` among the `19` skips (`52 / 70` total exit `0`); `11` of `19` skips are Windows/network/socket/CRAN-install/configure-time tests |

### Performance vs GNU R 4.6.2

Measured natively on Apple Silicon (`target/release/r-host-cli` at `a4e4cd0e9` vs Homebrew GNU R 4.6.2 linked against OpenBLAS; `Sys.time()` median of 7 runs, exact numerical parity on all 10 workloads):

| Workload | GNU R 4.6.2 | Rust | Rust / GNU |
| --- | ---: | ---: | ---: |
| `scalar_loop_50000` | 9.516 ms | **0.776 ms** | **0.08×** |
| `sum_dense_250000_x16` | 8.841 ms | **0.081 ms** | **0.01×** |
| `sum_seq_250000_x100` | 9.107 ms | **0.204 ms** | **0.02×** |
| `sum_colon_250000_x100` | 9.335 ms | **0.225 ms** | **0.02×** |
| `unlist_15000` | 0.639 ms | **0.255 ms** | **0.40×** |
| `vec_arith_250000` | 2.590 ms | **1.325 ms** | **0.51×** |
| `crossprod_150` | 0.526 ms | **0.309 ms** | **0.59×** |
| `lapply_closure_15000` | 16.336 ms | **14.925 ms** | **0.91×** |
| `lapply_unlist_15000` | 17.027 ms | **16.613 ms** | **0.98×** |
| `grouped_agg_20000` (cold 1st call) | 5.532 ms | 12.487 ms | 2.26× |

Warm `grouped_agg_20000` (after `stats::model.frame` loads) drops to **7 ms vs 5.5 ms**. These are microbenchmarks, not a general claim across every R workload; compact-sequence reductions benefit from closed-form sums and lazy ALTREP ranges.

The remaining limits are concrete and upfront:

- **Packages:** all 13 bundled standard libraries (`base`, `stats`, `graphics`, `grDevices`, `utils`, `datasets`, `methods`, `splines`, `stats4`, `compiler`, `tools`, `grid`, and Wasm-portable `parallel`), pure-R source packages, and installed GNU lazy-load (`.rdx`/`.rdb`) databases work through the virtual filesystem, while arbitrary compiled C/C++/Fortran CRAN binaries (`dyn.load`) remain unsupported in the browser and portable builds.
- **Standard library boundaries:** `parallel` provides the complete 38-export API with deterministic single-worker execution and L'Ecuyer-CMRG streams on single-threaded Wasm (no OS fork/socket worker processes), and the remaining 14 omitted `base` symbols are host-only C-DLL/socket/FIFO/curl/zstd bindings (`dyn.load`, `socketConnection`, `fifo`, `curlGetHeaders`, `zstdfile`), alongside arbitrary host locales and translated message catalogs.
- **Graphics:** advanced `grid` semantics and exact GNU R font typography still need work. The website uses Vello CPU; GPU presentation is a separate integration surface.
- **Safety:** the interpreter, heap/GC, parser, statistics, graphics, runtime, and Wasm crates (`r-core`, `r-base`, `r-stats`, `r-graphics`, `r-graphics-engine`, `r-runtime`, `r-wasm`, `r-uniffi`) contain zero `unsafe` code (`#![forbid(unsafe_code)]` across core subsystems); the only `unsafe` blocks in the workspace are thin native `libm`/`libc::getrusage` FFI wrappers unused on WebAssembly. The runtime is experimental and is not a security boundary for untrusted programs.
- **Resource limits:** the browser has a worker timeout and a combined 1 MiB console capture limit. The browser also enforces a 64 MiB R arena budget, bounded result export, and a 256 MiB Wasm linear-memory ceiling. Browser overhead and AI model weights are separate; native hosts must configure their own limits.

See the [compatibility review](docs/compatibility-review.md), [conformance dashboard](docs/conformance.md), and [graphics contracts](docs/loess-and-portable-graphics.md) for the exact scope and per-package breakdown. The [workbench guide](apps/workbench/README.md) covers Android device requirements and browser runtime options.

## Evidence over percentages

The checked-in inventory is generated by `python3 scripts/capability_report.py` into [docs/capability-evidence.md](docs/capability-evidence.md). CI rejects that file when it disagrees with the fixtures, upstream dispositions, or package manifest. Those counts are declared evidence, not an implementation percentage, and not a claim that every listed case passed on a given commit. Browser tests also exercise actual Wasm execution, memory limits, theme accessibility, and auto/manual behavior.

The compatibility oracle is pinned to GNU R source commit [`bac583951b`](oracle/r-oracle.json). Tests compare against that exact revision; the [test contract](docs/conformance.md) explains provenance, upstream tests, Miri and GC stress coverage.

```bash
scripts/cargo_dev.sh test --workspace
scripts/cargo_dev.sh clippy --workspace --all-targets -- -D warnings

# Install the exact GNU R oracle, then use its printed bin directory:
./scripts/install_r_oracle.sh
PATH="/path/to/R/bin:$PATH" ./scripts/conformance_parity.sh --strict
```

Local builds use `scripts/cargo_dev.sh` to keep Cargo flags unchanged while pruning obsolete target binaries; see [AGENTS.md](AGENTS.md) for cache and cleanup details.

## Build something with us

The most useful contributions close a real contract: a small R program, its GNU R result, and a focused implementation or regression test. Good next areas include package loading, grid units and viewport trees, typography, memory budgets, and embedding-boundary fuzzing.

| Inside the repository | Purpose |
| --- | --- |
| [`crates/r-math`](crates/r-math) | Standalone distribution, special-function and random-number routines |
| [`crates/r-core`](crates/r-core) | Object model, generational heap, GC, parser and evaluator |
| [`crates/r-base`](crates/r-base) | Base R builtins and the primitive registry |
| [`crates/r-stats`](crates/r-stats) | Statistics builtins: distributions, samplers and the loess/predict modeling chain |
| [`crates/r-graphics`](crates/r-graphics) | Graphics builtins: plots, axes, colors, devices and `par()` |
| [`crates/r-runtime`](crates/r-runtime) | Owned host API, session handles and resource limits |
| [`crates/r-wasm`](crates/r-wasm) | Browser runtime boundary |
| [`crates/r-graphics-engine`](crates/r-graphics-engine) | Portable graphics and mathematical layout |
| [`website`](website) | React showcase, editor, examples and local AI |
| [`apps/workbench`](apps/workbench) | Native Android and Kotlin/Wasm workbench with [setup and usage instructions](apps/workbench/README.md) |
| [`crates/r-uniffi`](crates/r-uniffi) | Mobile bindings for R sessions, plots and cancellation |
| [`tests`](tests) | Differential, conformance and upstream test evidence |
| [`docs`](docs/README.md) | Maintained contracts, verification and release guides |

Root configuration files are used by Cargo, formatting, CI and agent tooling.
`.cargo` must stay here for Cargo discovery. `LICENSE` and `NOTICE.md`
preserve license discovery and upstream attribution. Generated artifacts belong
under `target/`; `r-source/` is an optional, ignored upstream reference checkout.
The Rust engine embeds exact pinned base R files from `crates/r-runtime/upstream`,
including their license and checksum manifest, so clean builds need no reference
checkout. CI authenticates these inputs with `scripts/validate_embedded_r_sources.py`.

Read the [architecture](docs/rust-r-port-architecture.md), [upstream port map](docs/upstream-port-map.tsv), and [contribution instructions](AGENTS.md) before changing runtime invariants. Work is tracked with `bd`.

## License & origins

**GPL-2.0-or-later**, matching upstream R. See [LICENSE](LICENSE); the pinned upstream R inputs keep their own license copy in `crates/r-runtime/upstream/COPYING`.

This project builds on the work of the R Core Team, the R Foundation, and R's contributors. The GNU R source reference is reproducible from a pinned revision; it is used to guide and verify the port. Rust changes do not erase that provenance.
