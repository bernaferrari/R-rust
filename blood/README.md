# R in Blood

This is an independent, partial R implementation. The parser, evaluator,
bytecode compiler, numerical routines, package loader, virtual filesystem
and SVG renderer are written in Blood. The CLI does not invoke Rust R,
GNU R, an external math library or a subprocess to evaluate R code. The
package pins Blood 0.0.25 and the Blood project's CSV, regex and XZ packages. The toolchain is pre-alpha.

**Implementation in progress.** The latest changes have not been built or
tested. The validation commands below are for the later comparison phase.

## Run a script

Install the [Blood toolchain manager](https://github.com/anomalyco/blood)
and run the following from the repository root. The version is selected by
`package.blood`, so other projects can keep their existing defaults.

```sh
cd blood
blood toolchain install 0.0.25
blood --version
blood run -- -e 'f <- function(x) x^2; f(1:5)'
blood build -o ./rblood
./rblood ../tests/conformance/cases/1216_everyday_seeded_resampling.R
printf 'mean(1:10)\n' | ./rblood -
```

The executable accepts one UTF-8 script, one expression string after `-e`,
or stdin. Each invocation starts a new session. Visible expressions and
explicit output go to stdout. Diagnostics go to stderr. The process exits
with status 1 for a script error and 2 for incorrect usage.

R file paths belong to the session. To move data across the host boundary,
give the CLI a pair of paths for each file or use `--import-dir HOST GUEST`
to copy a directory tree. Directory imports skip symbolic links and special
files. Imports happen before evaluation and exports happen only after
successful evaluation. An export can overwrite its host destination.

```sh
printf 'x,y\n1,3\n2,4\n3,8\n4,9\n5,11\n' > observations.csv
./rblood --import observations.csv data.csv --export fit.svg fit.svg -e '
    d <- read.csv("data.csv")
    fit <- lm(y ~ x, d)
    svg("fit.svg")
    plot(d$x, d$y)
    lines(d$x, fitted(fit))
    invisible(dev.off())
    coef(fit)
'
```

The CLI looks for the repository's shared `crates/r-base/src/assets/datasets/values.rds`
when launched from the repository root or `blood/`. Run
`./rblood -e 'summary(lm(mpg ~ wt, datasets::mtcars))'` to exercise the
archive. For a standalone deployment, pass `--datasets FILE` before import
and export flags. The interpreter decodes this data itself. The file contains
108 datasets from R 4.7.0 and is optional for scripts that do not use them.

## Interpreter boundaries

* `syntax/` turns UTF-8 source into an arena of nodes with byte offsets.
  Roots and child links are indices. The parser has no runtime dependencies.
* `eval/` owns each session's code, lexical frames, lazy promises, closures,
  options, handlers, random stream, files and graphics device. A closure can
  refer to an earlier submission. Calls release temporary frames and promises
  when no captured scope escapes. Control transfers and R errors are distinct.
  Quoted calls retain argument tags and formals. Evaluation and compilation
  rebuild syntax directly from language objects. A literal pool retains
  values with no source representation, including environment handles.
* `compiler/` lowers R expressions to session-local stack instructions.
  The GNU R bridge retains a separate integer instruction vector and
  constant pool for persistence. The reader handles nested code, repeated
  language objects and argument tags. The decoder maps common operations,
  branches and calls into local plans and checks branch destinations and
  stack heights. For other instructions it compiles the saved expression
  before execution. Incompatible versions revert to the saved expression.
  `cmpfun`, `compile` and JIT compilation emit version 12 code. The default
  JIT level is zero. The compiler package reads and writes compiled scripts
  through `loadcmp` and `cmpfile`. `compiler::disassemble` exposes the GNU instruction
  names and constants. `.Internal(disassemble(code))` returns numeric words.
* `packages/` reads source trees, installed package metadata and lazy-load
  databases from guest library directories. Each namespace has its own
  imports, exports, methods and hooks. Bindings imported or attached from
  the same database share promises. Persistent references carry shared
  enclosures across database entries. `methods/` owns S4 class definitions,
  inheritance, coercions and generic method selection.
* `value.blood` defines the common values, typed missingness, attributes and
  identity handles. `vectors/` handles coercion, indexing, replacement,
  recycling and grouping. `print.blood` formats values independently of the CLI.
* `numeric/`, `probability/`, `distributions.blood` and `tukey.blood` implement
  numerical operations on those values. Noncentral chi-square, beta and
  F calculations use Poisson mixtures. Noncentral t calculations integrate
  over the conditional normal distribution. Formula expansion and matrix
  construction live in `eval/`. Fitting and prediction share predictor
  transformations, interaction ordering and training factor levels.
* `descriptive/` handles density estimation, Fourier transforms, smoothers
  and related statistics. `optimization/` separates R callbacks from the
  numerical search and integration routines. `learning/` handles clustering
  and local regression. `timeseries/` covers time indexes, filtering,
  state-space models, ARIMA and forecasting.
* `random/` implements generator state, normal draws and distribution
  samplers. `eval/random.blood` owns the default engine and sampling logic.
  The global `.Random.seed` binding allows saving and restoring a stream.
* `calendar/` implements civil dates, time zones and duration arithmetic.
  Embedders can use `set_time(seconds)` with a Unix timestamp. The CLI samples
  the clock at the start of a run. Pure sessions start at the Unix epoch.
* `serialization/` reads and writes R version 2 and 3 streams in ASCII,
  hexadecimal ASCII, XDR and native little-endian binary. It registers each
  environment before reading its bindings so closures, parents and cycles
  can refer to the same frame. It handles promises, active and locked
  bindings, S4 slots, pairlists and common compact vectors. The file layer
  supports gzip, bzip2 and XZ. Raw LZMA2 records share the XZ decoder.
  `infoRDS` exposes stream version and encoding. Use `set_datasets(bytes)`
  to supply a named list from a shared RDS archive.
* `io/`, `tables/` and `graphics/` share session-owned byte storage.
  The evaluator manages text connection bindings, output sinks and captures.
  `main.blood` performs host I/O. The separate `rblood.verify` executable
  reads the repository's conformance fixtures.

For embedding, create a `rblood.Session.new()` and call `session.run(source)`.
The return value is the last R value, including invisible results. After each
run, inspect `output()`, `diagnostics()` and `visible()`. These are per-run
observations. Bindings, files and the random stream persist. Use `write_file`
and `read_file` to exchange bytes. A parse failure runs no expressions. An
evaluation error leaves changes from earlier expressions in the session.

## Evaluation modes

Both modes use the same R source and session state. This example keeps
the plain closure so a later comparison can exercise both paths.

```r
f <- function(x) {
    shifted <- x - mean(x)
    if (length(x) > 1L) sum(shifted ^ 2) else 0
}
compiled <- compiler::cmpfun(f)
compiler::disassemble(compiled)
compiled(1:5)
```

## Import a package

Copy a library containing source or installed packages into the guest
filesystem. The guest path below is independent of the host library path.

```sh
./rblood --import-dir ./my-library /lib -e '.libPaths("/lib"); library(example)'
```

A source package can supply `DESCRIPTION`, `NAMESPACE` and `R/*.R` files.
For an installed package include its `Meta/`, `R/` and `data/` directories.
The loader reads `R/<package>.rdx` and `.rdb`, `R/sysdata` and `data/Rdata`
when present. Database compression modes 0 through 3 cover stored, zlib,
bzip2 and raw LZMA2 payloads. Import dependencies into the same library
or add their guest directories to `.libPaths()`. Guest code cannot load
a shared library from the host.

## Test and compare

Run all commands from this directory so fixture paths resolve correctly.

```sh
blood test
blood test --release
blood check
blood lint
blood build -o ./rblood
blood run rblood.verify.main -- 1216_
blood build rblood.verify.main -o ./verify
./verify > results.tsv
```

The verifier runs both successful and expected-error scripts in fresh sessions
against the same checked-in goldens as the Rust port. It prefers the UTF-8
golden when present. Each line reports the outcome and fixture path. The last
line reports the totals. A wrong success or failure status always fails.
`exact` requires identical bytes after joining output, diagnostics and the
formatted error. `normalized` permits carriage returns, trailing ASCII
whitespace and trailing blank lines. The verifier exits 1 if any case
fails. A prefix that matches nothing exits 2.

Keep raw output, exit status, diagnostics and the toolchain version when
comparing implementations. Compare the same fixtures and explicit seeds
before interpreting timing measurements. The verifier includes parsing,
fixture reads and comparison overhead.

## Known limits

Compatibility and numerical accuracy remain unverified. The interpreter
implements a subset of base R, its standard packages and S4 dispatch.
Packages that depend on native extensions require corresponding Blood
implementations. Namespace conditionals and package catalogs are partial.
The lazy-load writer uses additional metadata for active bindings, locks
and omitted arguments that other readers may ignore.

GNU bytecode versions 9 through 12 share an instruction table. Some
operations rely on the original R expression and its supported primitives.
External pointers, weak references, live connections, custom ALTREP classes
and arbitrary self-referential attributes are outside the supported stream
format. The bzip2 reader excludes legacy randomized blocks. XZ decoding
requires a single LZMA2 filter per block.

The default unseeded stream starts from seed 1. Use explicit seeds for
comparisons. The current and legacy BTPE samplers are selectable, but
exact stream consumption is unverified. Very large noncentral mixtures
use a moment-matched approximation. Fisher's exact test bounds table
enumeration. Optimization and smoothing algorithms can converge differently.
Time zone support uses a limited set of civil rules and lacks a full
historical database. Some functions accept only common argument combinations.

File operations are in memory. Multiple graphics devices can retain separate
plot state. SVG is the file output format and `pdf(NULL)` discards output.

The evaluator limits nesting to 160 and steps to five million per submission.
Many vector operations cap lengths at ten million. These checks do not bound
total memory or CPU consumption. A long-lived session can retain parsed code
and captured frames. Run untrusted scripts in a separately restricted process.
