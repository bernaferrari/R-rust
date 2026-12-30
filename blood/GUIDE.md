# R in Blood

This is an independent, partial R implementation. The parser, evaluator,
bytecode compiler, numerical routines, package loader, virtual filesystem
and graphics devices are written in Blood. The CLI does not invoke Rust R,
GNU R, an external math library or a subprocess to evaluate R code. The
package pins Blood 0.0.25 and the Blood project's CSV, regex, XZ and HTTP packages. The toolchain is pre-alpha.

See the [current validation results](migration/README.md#current-validation)
for the build, unit tests, shared conformance cases and standalone R scripts.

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

The executable accepts one script, one expression string after `-e`,
or stdin. Each invocation starts a new session. Visible expressions and
explicit output go to stdout. Diagnostics go to stderr. The process exits
with status 1 for a script error and 2 for incorrect usage. Use `--args`
after the script or expression to pass trailing arguments. For example,
`./rblood -e 'commandArgs(TRUE)' --args one two` makes both words available
to the guest.

With stdin, R expressions and data share a cursor. A call to `readLines()`
or `scan()` consumes the following input before evaluation resumes. A blank
line terminates a console scan. Script files with non-UTF-8 bytes also use
this mode so inline data can be decoded with `iconv()`. Source lines must
still be UTF-8. The default evaluation budget is five million steps per
submission. Use `--max-steps` with a positive integer for larger workloads.

```sh
printf 'x <- scan(quiet=TRUE)\n1 2 3\n\nsum(x)\n' | ./rblood -
./rblood --max-steps 25000000 ../r-source/tests/utf8.R
```

Embedded sessions accept input through `set_stdin(text)` and command-line
arguments through `set_command_args(args)`. Include the `--args` separator
when setting a full argument vector. Guest input is independent of browser
commands. The default input is empty. Use `set_process_time(user, system,
elapsed, children_user, children_system)` to supply the five values for
`proc.time()`. They default to zero.

### Debug a script

Use `--debug` with a script file or `-e` to reserve stdin for browser commands.
For example, the following script stops before the assignment to `y`.

```sh
./rblood --debug -e 'f <- function(x) { y <- x + 1; y * 2 }; debugonce(f); f(3)'
```

At the first prompt, enter `x <- 10`, then `n`, then `y` to inspect the new
local value. Use `s` to step into a closure, `f` to finish the current loop
or function, `where` to show the call stack, `c` to continue, or `Q` to quit
the current submission. An incomplete expression continues on the next line. A paused frame
shares its bindings with the command evaluator. Debugging can execute
arbitrary R expressions with the same guest access as the script.

The CLI replays the script from its initial session snapshot when you answer
a prompt. The snapshot fixes the clock, guest files and initial random state.
Only the final run exports files. Earlier output is suppressed on replay.
Stepping through a long computation this way can be expensive.

Embedded sessions execute once. Supply a sequence with
`session.set_debug_commands(["x <- 10", "n", "y", "c"])`. An empty queue
continues automatically unless terminal input is enabled. Source stepping retains the compiled plan.
Use `--debug-bytecode` or `session.set_bytecode_debugging(true)` to step
through compiled closures by GNU word offset and opcode. The internal
`bcprofstart`, `bcprofcounts` and `bcprofstop` operations count executed VM
instructions per session. They do not sample wall time.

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

## Help topics

`?stats::lm`, `?lm(y ~ x)` and `help("lm", package = stats)` look up
help pages by their Rd aliases. Arguments in a call supplied to `?` stay
unevaluated. The result identifies the matching package and help page.
The interpreter does not render Rd or open an external help viewer.

The checked-in index was generated from the [GNU R source mirror](https://github.com/wch/r-source/tree/d4cc5d9e196a144bbb087a798bb945b37121383b/src/library)
at `d4cc5d9e196a144bbb087a798bb945b37121383b`. Regeneration requires
that checkout in `r-source/` at the repository root. Normal builds use
the checked-in index. Run these commands from `blood/` to regenerate it.

```sh
blood run rblood.help_index.main > packages/help_aliases.tmp &&
  mv -f packages/help_aliases.tmp packages/help_aliases.blood
```

For packages installed in the session, the interpreter also reads
tab-separated alias and page pairs from `help/AnIndex`.

## Interpreter boundaries

* `sexp/` owns the typed object heap. Ordinary bindings and forced
  promises store handles. Pairlists, calls, expression vectors, lists,
  strings and attributes carry edges to other nodes. A symbol table interns
  names. Character atoms have separate caches for text and byte strings.
  Integer and logical payloads use 32-bit storage. Real and complex
  payloads retain R's NA representation separately from ordinary NaNs.
* `altrep/` stores long integer and real unit-step ranges as a start,
  step and count. Ranges of 64 or more elements can stay compact through
  indexing, contiguous slices, selected arithmetic, summaries and version
  3 serialization. Deferred numeric strings retain their decimal mark and
  scientific notation penalty. String region reads intern only the requested
  atoms. Base wrappers retain their sort and missingness metadata until a
  write detaches the vector. Dense kernels request bounded expansion.
* [ALTREP extensions](altrep/README.md) include read-only and writable
  guest file mappings, a session-local Blood class registry and lazy
  run-length vectors for large `inverse.rle()` results. An in-bounds
  write that preserves storage type updates the shared guest entry.
  Type changes and extensions detach. Standalone values are snapshots.
* `resources/` traces lexical scopes, closures, promises, code, heap
  handles and external resources. A weak value becomes reachable through
  its key. The collector queues finalizers, then traces again if a callback
  may have restored reachability. External pointer tokens are opaque.
* `syntax/` turns UTF-8 source into an arena of nodes with byte offsets.
  Roots and child links are indices. The parser has no runtime dependencies.
* `eval/` owns syntax, lexical frames, promises, closures, and dynamic
  evaluation contexts. A closure retains its defining environment. Each
  invocation records its caller separately for stack inspection and
  nonlocal returns. A promise keeps its original expression for
  `substitute()` and may also hold compiled code. Forwarded dots share
  promises, including their cached results. Calling handlers run at the
  signal site. Exiting handlers and restarts identify their destination
  with a session-local token. Closures and scoped evaluations share an
  activation boundary. Each pending `on.exit()` action can inspect the
  current result with `returnValue()` and replace it with `return()`.
  Interpreted and compiled loops register their environments so a lazy
  argument can transfer control back to the loop that supplied it.
* `compiler/` emits version 12 GNU R bytecode. Local compilation, JIT,
  `.Internal(mkCode)` and deserialization use the same decoder. It checks
  constant indices, instruction boundaries, switch tables and stack state
  at branch joins before installing a plan. Execution keeps values, open
  calls, iterators and loop contexts separate. Direct variable loads can
  retain immutable SEXP handles across callbacks. The collector sees the
  live handles of each suspended activation.
  The instruction stream and pool remain available for serialization,
  `compiler::disassemble` and `.Internal(disassemble(code))`. A version
  mismatch can use the saved expression. Unknown instructions in supported
  streams are errors. Explicit guards handle masked functions and special
  forms keep access to the original call. JIT defaults to off. Level 3
  includes top-level loops. `cmpfile` and `loadcmp` use guest files.
* `packages/` reads source trees, installed package metadata and lazy-load
  databases from guest library directories. Each namespace has its own
  imports, exports, methods and hooks. Bindings imported or attached from
  the same database share promises. Persistent references carry shared
  enclosures across database entries. `methods/` owns S4 class definitions,
  inheritance, coercions and generic method selection. S3 and S4 group
  dispatch share the evaluator's argument promises.
* `value.blood` defines evaluator work buffers. A dense snapshot can
  carry reference IDs, so it belongs to the session that produced it.
  `vectors/` handles coercion, indexing, replacement,
  recycling and grouping. `print.blood` formats values independently of the CLI.
* `numeric/`, `probability/`, `distributions.blood` and `tukey.blood` implement
  numerical operations on those values. Noncentral chi-square, beta and
  F calculations use Poisson mixtures. Noncentral t calculations integrate
  over the conditional normal distribution. Formula expansion and matrix
  construction live in `eval/`. Fitting and prediction share predictor
  transformations, interaction ordering and training factor levels.
  The spline bases from `splines::ns()` and `splines::bs()` store the
  training knots and boundary conditions for new observations. Natural
  splines continue linearly beyond the boundaries. `princomp()` accepts
  formulas, observation matrices and covariance estimates. A covariance
  matrix alone supplies no center, so scores for new rows are missing.
* `descriptive/` handles density estimation, Fourier transforms, smoothers
  and related statistics. `optimization/` separates R callbacks from the
  numerical search and integration routines. `learning/` handles clustering
  and local regression. `timeseries/` covers time indexes, filtering,
  state-space models, ARIMA and forecasting. Vector autoregression shares
  the multivariate Yule–Walker and Burg kernels with the stats routines.
  `predict.ar()` uses the selected lag matrices and preserves the time
  index. Multivariate forecast standard errors are returned as missing.
  With `na.action = na.pass`, Yule–Walker fits retain gaps between
  observations and require all columns to be missing on the same rows.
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
  bindings, S4 slots, pairlists and common compact vectors. It preserves
  external pointer tags and protected objects, clears native tokens on
  restore and decodes weak references as empty registrations. The file layer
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

## Working with SEXP handles

Use `Session.run_sexp`, `parse_sexp` or `unserialize_sexp` when the host
needs to retain an R object. Each successful call protects its result once.
The following example reads a small window without allocating a billion
integers. Host element and region indices start at zero. R subscripts retain
their ordinary one-based semantics.

```blood
let session = rblood.Session.new()
let x = session.run_sexp("x <- 1:1000000000")?
let last = session.integer_region(x,999999997,3)?
assert last == [999999998,999999999,1000000000]
session.unprotect(1)?
```

* `Sexp` is an opaque slot and allocation token. A recycled slot cannot
  validate the previous handle. Each allocation receives a process-wide
  unique token, so unrelated sessions reject each other's handles. Transfer
  portable objects through `serialize_sexp` and `unserialize_sexp`.
* Constructors and accessors return unprotected handles by default. Use
  `protect` or `pin` before retaining one across a collection. `with_roots`
  restores the caller's stack depth on success and failure. Its return
  value is unprotected. `protect_with_index` returns a token for
  `reprotect` that expires when that stack entry is popped.
  `preserve_object` and `release_object` count long-lived host references.
* `find_var` returns a lazy promise without forcing it. `force` caches
  its result. `promise_expr` retains the original expression. Inspect the
  formal pairlist, body and lexical scope with `closure_formals`,
  `closure_body` and `closure_env`. `eval_sexp` takes an explicit environment.
* `compile_sexp` returns a compiled closure or a bytecode object.
  `bytecode_words`, `bytecode_constants` and `bytecode_expr` expose snapshots
  of a bytecode object's instructions, pool and saved expression.
  `make_bytecode` takes an integer vector and a list. The first pool entry
  is the saved expression and instruction offsets count the version word.
  Protect returned handles before keeping them across a collection.
* Simple assignments share the original object. For ordinary nested lists,
  replacing an existing literal `$` or `[[` selection copies the changed
  path. Untouched children stay shared. Class methods, computed subscripts
  and resizing use the general replacement machinery. `inspect` and
  `tracemem` report allocation labels without exposing addresses.
* `collect_garbage` requests a full pass between calls. Automatic collection
  and callbacks run at top-level statement boundaries. `finish` drains
  on-exit finalizers. Read the final output and diagnostics afterwards.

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

Use `package.skeleton()` to create a source package in the guest library.
It can copy and inspect declarations from `code_files` or save functions and
datasets from an environment. Declaration discovery is static. It cannot
discover names created by executing arbitrary source code. The generated
DESCRIPTION and help pages need editing before distribution.
`tools::checkRdContents(dir = "example")` checks the package's Rd pages
for missing descriptions, undocumented arguments and common placeholders.

Build and install a local R source package inside one guest session.

```sh
./rblood --import-dir ./example /src/example -e '
  dir.create("/lib")
  stopifnot(system("R CMD build /src/example") == 0)
  archive <- list.files(pattern = "^example_.*[.]tar[.]gz$")
  install.packages(archive, lib = "/lib", repos = NULL, type = "source")
  library(example, lib.loc = "/lib")
'
```

The build command archives source files without parsing them. The installer
also accepts a source directory. It checks the package name,
version, namespace, source file order and R syntax, then commits the staged
files to the session library. A failed batch leaves the library unchanged.
The guest commands `R CMD INSTALL` and `R CMD REMOVE` accept `-l LIB`.
A local `R CMD check` accepts an archive or directory and writes its
log, generated example source and captured example output under
`<package>.Rcheck`. It installs and loads the package in a separate
guest session. It parses examples inside `\donttest` and executes those
examples only with `--run-donttest`. Use `--no-examples` to skip example
processing. This check covers installation, loading and Rd examples.
It does not run the full GNU package test, manual or dependency checks.
The internal `tools:::run_Rcmd()` helper uses the guest command interpreter
and can capture diagnostics in the same log as standard output. A parse
error identifies the source file, line and column.
This path does not run configure scripts, compile native code, download
repository dependencies or build binary packages. Installation is local
to the session. Export a source archive to keep it for another run.

`tar()` writes uncompressed or gzip-compressed ustar archives. `untar()`
also reads bzip2 and XZ streams and recognizes PAX paths and GNU long
names. Extraction supports regular files and directories. It rejects
invalid header checksums, absolute paths, parent traversal and link entries.

`demo()` reads package demo scripts and their index in the guest filesystem.
For example, with a local R source checkout, run a demo with
`--import-dir ../r-source/src/library/graphics/demo /rport/builtin-library/graphics/demo -e 'demo(plotmath)'`.
The CLI doesn't bundle the demo scripts. `tools::pkgVignettes()` discovers
vignette sources and products, and `tools::getVignetteInfo()` reads installed
`Meta/vignette.rds` indices. These operations don't run a document compiler.

### Guest commands and connections

`system`, `system2`, and `pipe` run a small command interpreter inside
the session. It handles quoting, variable expansion, assignments, pipelines,
conditional lists and redirects. Its commands include `cat`, `cp`, `echo`, `printf`,
`printenv`, `pwd`, `sleep`, `true`, `false`, `exit`, and `sh -c`. An unknown
executable returns status 127. No command starts a host process. Commands run
synchronously even for `wait = FALSE`. Pipe input and output are buffered as
UTF-8. Close a writable pipe to run its consumer.

Use `Session.register_program(path, callback)` to install a pure Blood command.
`Sys.which()` and the guest shell resolve registered paths using the session's
`PATH`. The [callback](io/programs.blood) receives the argument vector, standard
input, environment and remaining timeout. It returns an exit status and an
ordered list of writes to standard output and standard error. Each write can
specify a delay in seconds. Delays and `sleep` consume virtual time. A timeout
preserves earlier writes and returns status 124. The session cannot preempt
a callback during its computation. `Session.unregister_program(path)` removes
the command.

Use `fifo` for a named queue. For a duplex connection, create a
`serverSocket`, connect to it with `socketConnection(port = ...)`, then call
`socketAccept`. Reads, writes and readiness checks use session-local queues.
There is no external DNS, TCP listener or blocking wait. The legacy utils
socket routines use the same queues. `socketTimeout` records the requested
value. Use `Session.set_file_choices` to queue paths for `file.choose()`.
A blank entry or an empty queue cancels the request.

`download.file` accepts guest `file://` URLs. Embedders can supply an HTTP
response using `Session.register_url(url, status, headers, body)`. Provide
header lines as strings and the body as bytes. `url`, `curlGetHeaders` and
`download.file` resolve the same registered responses. Redirects can target
another registered URL. The evaluator has no live socket access.

For a live HTTPS input, pass `--fetch-url URL` once per resource. Before
running R code, the CLI makes one GET per flag using Blood's HTTP and TLS
packages and registers the status, headers and body. Guest reads of the
same URL share that response. A redirect target needs its own input.
The last registration of a URL wins. The transport rejects plain HTTP
and private destinations and limits each request to 15 seconds and 32 MiB.
An HTTP error such as 404 is available to R as a response. A transport
failure stops the CLI before evaluation.

```sh
./rblood --fetch-url https://developer.r-project.org/inet-tests/ch11b.dat \
  -e 'length(readLines("https://developer.r-project.org/inet-tests/ch11b.dat"))'
RBLOOD=./rblood sh migration/live-http.sh
```

Use public test data only. Blood's TLS package is pre-alpha and unaudited.
The HTTP dependency requests Clock, Fs, Net, Process, Random and Scheduler
capabilities. Only the CLI provides the live client for an explicit fetch.
With no fetch flags, URL operations continue to use session data only.

Use `--http-cache DIR` to preload captured responses. Each nonempty line in
`DIR/index.tsv` contains a URL, HTTP status and optional server address
separated by tabs. Entries start at one and read sibling files named
`1.headers`, `1.body`, and so on. Header files are UTF-8 and bodies are
binary. The index cannot specify host file paths. The guest resolves only
registered addresses and can exchange HTTP/1.0 HEAD and GET requests for
captured HTTP resources through the legacy socket API. The optional
[capture script](migration/capture-http.sh) fetches public test inputs
outside the evaluator. Use a fresh directory and keep it to repeat a run.

The guest starts with UTF-8 character handling. To enable message lookup,
import a catalog into `/rport/share/locale/LANG/LC_MESSAGES/DOMAIN.mo`
or the corresponding `.po` path. For example, GNU R's French base catalog
uses `fr/LC_MESSAGES/R-base.po`. The reader supports both byte orders for
compiled catalogs, language preferences and plural expressions.

`tools::CRAN_package_db()` and the CRAN check and source metadata readers
accept a guest `file://` mirror or registered responses. Set `R_CRAN_WEB` and
`R_CRAN_SRC` to override the CRAN repository in `options(repos = ...)`.
If neither is configured, discovery checks the session's repositories file
before using the standard CRAN URL.

### Minimize a function from Blood

`minimize_bfgs(start, control, objective, gradient)` uses the same search as
unconstrained `optim(method = "BFGS")`. Supply callbacks that accept the full
parameter vector and return `Result<f64,Error>` and `Result<Vec<f64>,Error>`.
In `BfgsControl`, an empty mask optimizes every parameter. Otherwise the mask
must have one entry per parameter and each false entry fixes that coordinate.
The result includes the final parameters, objective, function and gradient
counts, and convergence flag. See the [Rosenbrock example](optimization/vmmin_tests.blood)
for the callback interface and registration as a session routine.

`nlm()` reads analytic derivatives from the scalar objective's `gradient`
and `hessian` attributes. It starts numerical differentiation with forward
differences and uses centered differences at subsequent points. It uses a
secant model when no Hessian is available. The default `gradtol` and
`steptol` are both `1e-8`. Set both explicitly when comparing iteration
counts to GNU R, where both default to `1e-6`.

### Register a Blood routine

`Session.register_routine` accepts a [BloodRoutine](routines/registry.blood)
with a package name, symbol, interface, fixed arity and callback. A callback
receives evaluated values and argument names. The package and interface
must agree with the calling symbol. For `.C` and `.Fortran`, return a list
of buffers in the original order with their original types and lengths.
The registry checks the result before returning it to R.

Use `Session.register_library(path, routines)` to give R control of the
lifetime of a package's Blood callbacks. `dyn.load(path)` activates them,
and `dyn.unload(path)` removes them. A symbol descriptor from a previous
load stays invalid if the library is loaded again. These paths identify
registrations in the session. They never invoke the host dynamic loader.

The [standard table](routines/catalog.blood) supplies built-in implementations.
Use `getNativeSymbolInfo`, `getDLLRegisteredRoutines` or `is.loaded` to inspect
the session. Registration never opens a host library.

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
whitespace and trailing blank lines. For expected errors only, `diagnostic`
also applies the shared conformance script’s rules for wrapped error text,
call stacks and the Rscript termination line. The error call and message
must still agree. The verifier exits 1 if any case
fails. A prefix that matches nothing exits 2.

Keep raw output, exit status, diagnostics and the toolchain version when
comparing implementations. Compare the same fixtures and explicit seeds
before interpreting timing measurements. The verifier includes parsing,
fixture reads and comparison overhead.

## Recommended packages and data

The CLI mounts the [bundled data](assets/recommended/SOURCES.md) from
`assets/recommended` when run in this directory or from the repository
root. Selected routines and datasets from MASS, Matrix, cluster, nlme and survival
are available. These packages have partial coverage. For example, the
conditional logistic fit handles stratified binary outcomes, and the
ordinal model and power calculations cover two unblocked groups.

`agnes` supports average, single, complete, weighted and Ward linkage.
Use `as.hclust` to convert a fitted tree or `coef` to calculate its
agglomerative coefficient. The clustering and density examples can be
rendered from this directory.

```sh
./rblood --export branches.png branches.png examples/clusters.R
./rblood --export density.png density.png examples/density.R
```

`help.search` searches aliases and imported manual pages. For `news()`,
import the appropriate GNU R `NEWS.Rd` file under `/rport/doc` or a
package's guest library directory. The [upstream runner](migration/upstream.sh)
shows the paths for R, R 3.x and Matrix.

## Known limits

The [migration inventory](migration/README.md) maps outstanding evaluator,
package and numerical work to the GNU and Rust source registries. It includes
searchable tables of entry points, exported names and registered routines.

The fixtures cover a subset of base R, its standard packages and S4
dispatch. Numerical accuracy outside the tested inputs remains uncertain.
Packages that depend on native extensions require corresponding Blood
implementations. Namespace conditionals and package catalogs are partial.
The lazy-load writer uses additional metadata for active bindings, locks
and omitted arguments that other readers may ignore.

GNU bytecode versions 9 through 12 share an instruction table. Opcode
coverage does not imply full compatibility with every primitive a program
can call. `.Call` resolves only routines implemented in Blood. Compiler
optimizations, source references, error formatting, interactive restarts
and the visible frames of callbacks can differ from GNU R. The virtual base
environment enumerates the available export catalog and interned names.
Custom ALTREP streams need a matching Blood class in the receiving session.
Live connections and arbitrary self-referential attributes are outside
the supported stream format. External resources
need host-side reconstruction after loading. The methods package has
partial class metadata and namespace resolution. Some ambiguous dispatch
diagnostics differ. Object size estimates assume a 64-bit R layout.
Collection timing defaults to zero without host measurements. The bzip2 reader excludes legacy randomized blocks. XZ decoding
requires a single LZMA2 filter per block.

The default unseeded stream starts from seed 1. Use explicit seeds for
comparisons. The current and legacy BTPE samplers are selectable, but
exact stream consumption is unverified. Very large noncentral mixtures
use a moment-matched approximation. Fisher's exact test bounds table
enumeration. Optimization and smoothing algorithms can converge differently.
Time zone support uses a limited set of civil rules and lacks a full
historical database. Some functions accept only common argument combinations.

File operations are in memory. Multiple graphics devices can retain separate
plot state. File output supports SVG, PDF, PostScript,
PNG and BMP. The raster devices draw paths, filled polygons and rotated
labels with a built-in bitmap font. Printable ASCII, the degree sign and
the Unicode minus sign are supported. Other glyphs use a fallback box.
`pdf(NULL)` discards output. Recorded plots replay evaluated drawing commands at the target
device size. Font metrics, transparency and shape rendering can differ
between devices. `windows()`, `X11()` and `quartz()` create headless devices.
`winProgressBar()` stores shared state in a session handle. Closing the bar
invalidates every alias. No native window or desktop widget appears.

The guest `tcltk` package tracks Tcl variables, widget lifetimes and
geometry managers in each session. Its command subset supports headless
programs. Native Tk rendering and arbitrary Tcl script evaluation are
unsupported.

To save the [line graph](examples/graphs.R) in three formats and render a
[clustered heatmap](examples/heatmap.R), run these commands from the Blood
package. The heatmap example also checks the tree classes and the row and
column permutations.

```sh
./rblood --export graphs.png graphs.png --export graphs.pdf graphs.pdf \
  --export graphs.svg graphs.svg examples/graphs.R
./rblood --export heatmap.png heatmap.png examples/heatmap.R
```

The evaluator limits nesting to 160 and steps to five million per submission.
Many vector operations cap dense lengths at ten million. Conversion from a
shared SEXP graph to a tree of evaluator buffers has a separate estimated
512 MiB expansion budget. The collector reuses heap slots and releases dead
arena payloads while preserving stable indices. Long-lived sessions can
retain arena capacity and interned symbols. These limits do not bound total
memory or CPU consumption. Run untrusted scripts in a restricted process.
