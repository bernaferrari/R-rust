# R in Blood

An independent R interpreter written in [Blood](https://github.com/anomalyco/blood).
Run R scripts, fit models and draw plots with the `rblood` CLI. The parser,
evaluator, bytecode compiler, numerical routines and graphics devices all run
in Blood. You can use it without installing GNU R or Rust.

[Get started](#get-started) · [Plot examples](#draw-a-plot) · [Benchmarks](#how-fast-is-it) · [Architecture](#inside-the-interpreter) · [Compatibility](#compatibility)

## Get started

Install the [Blood toolchain manager](https://github.com/anomalyco/blood), then
clone the repository so the CLI can load its bundled datasets.

```sh
git clone https://github.com/bernaferrari/R-rust.git
cd R-rust/blood
blood toolchain install 0.0.25
blood build --release -o ./rblood
./rblood -e 'fit <- lm(mpg ~ wt, mtcars); round(coef(fit), 4)'
```

```text
(Intercept)          wt
    37.2851     -5.3445
```

The built-in `mtcars` dataset contains 32 cars. The fitted line predicts
about **5.34 fewer miles per gallon** for every additional 1,000 pounds of
weight. Both coefficients agree with GNU R to the four decimals shown.

## Draw a plot

| [Density of 1,800 simulated points](examples/density.R) | [Clustered sales by quarter](examples/heatmap.R) |
| :---: | :---: |
| [![Density plot with a dark diagonal band](examples/density.png)](examples/density.R) | [![Sales heatmap with row and column dendrograms](examples/heatmap.png)](examples/heatmap.R) |

```sh
./rblood --export density.png density.png examples/density.R
./rblood --export heatmap.png heatmap.png examples/heatmap.R
```

R scripts write to an in-memory filesystem. The first path after `--export`
names the file inside R. The second is where the CLI saves it on your machine.
Try changing the palette in [density.R](examples/density.R) or compare two
ways to build a dendrogram in [clusters.R](examples/clusters.R).

## How fast is it?

**1,000 linear fits took 144.8 ms of CPU time in Blood and 289.5 ms in GNU R**
on an Apple M2 Max. Both programs ran the same R code and printed the final
coefficients once.

| Work per process | R in Blood | GNU R 4.6.2 |
| --- | ---: | ---: |
| Start and print `1` | 13.6 ms | 106.7 ms |
| Fit `lm(mpg ~ wt, mtcars)` once | 14.2 ms | 110.9 ms |
| Fit it 1,000 times | 144.8 ms | 289.5 ms |

Each cell is the median of 11 fresh processes after two warmups. The
[benchmark harness](benchmarks/) alternates execution order and checks that
both programs print identical output. CPU time includes startup and exit,
which account for much of the single-fit cost. The results describe this
model and machine. See the [individual CPU and wall times](benchmarks/results.json).

## Inside the interpreter

| Follow an R expression | Where to look |
| --- | --- |
| Parse source and retain byte offsets for diagnostics | [syntax](syntax/) |
| Resolve names, force promises and dispatch methods | [eval](eval/) |
| Compile expressions to bytecode | [compiler](compiler/) |
| Store objects, attributes and shared references | [sexp](sexp/) |
| Keep ranges compact and materialize values on demand | [altrep](altrep/) |
| Trace reachable objects and run finalizers | [resources](resources/) |
| Draw to PNG, SVG, PDF and other devices | [graphics](graphics/) |

## Compatibility

The [validation snapshot](migration/README.md#current-validation) reports
**1,309 of 1,309 shared conformance cases matched** and **765 unit tests passed**.
All 110 runtime fixtures and 68 upstream R scripts exited successfully.
The upstream run checks exit status only. Some network tests replay captured
responses.

This is a partial implementation. Check the [known limits](GUIDE.md#known-limits)
before relying on a particular package or native extension. The
[interpreter guide](GUIDE.md) covers debugging, package imports, embedding
and the object model.
