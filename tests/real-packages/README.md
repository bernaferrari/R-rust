# Real package differential

From the repository root, put the pinned GNU Rscript on PATH and run

```sh
python3 scripts/real_package_corpus.py > package-results.json
```

Pass `--native /path/to/native-r` to reuse an exact conformance runner.
The default builds one using the everyday analysis runner. Pass `--strict` to
fail on every mismatch, including known gaps. The ordinary check allows only
the recorded differences. An unexpected GNU install or probe failure, a new
native error, a different load version, or another mismatched value fails it.

The manifest pins eleven CRAN source archives by name, version and SHA-256.
It contains executable R. Review the archive and probe code before changing
a pin or the review digest. The runner checks paths, hashes and file types
before extraction. No downloads, package test suites or automatic Rd example
execution are involved. Each package runs in fresh processes with private
home, temporary directory and libraries. Run only trusted code because these
processes retain host access.

GNU installs all eleven archives with R CMD INSTALL. Install the C and
Fortran toolchains required by the pinned GNU build, including gfortran on
PATH. The runtime loads source with the package root as its working directory
for package-relative tools. The runner stages inst/ data at installed paths.

| Native execution | Packages | Selected checks |
| --- | --- | --- |
| Pure R | fortunes, praise, R6, rematch, zeallot, whisker, crayon | CSV contents, seeded templates, class generators, captured dates, destructuring and styles |
| Pure R | poorman, tinyplot | mtcars grouping and warnings, airquality factors, plotting type construction |
| Registered Fortran provider | KernSmooth | Binned density on faithful and the mass of the resulting estimate |
| Registered C provider | nnet | Seeded iris3 neural network, convergence and held-out confusion matrix |

Only the GNU installation compiles third-party code. The native probes exercise
the selected registered Rust routines. Other compiled packages remain classified
as unsupported. A missing GNU toolchain is an oracle setup failure. This lane
measures native source loading and excludes native installation, Wasm and device
rendering.

The JSON report separates these execution modes and includes stdout, stderr and
exit status. Probe numbers follow manifest order, starting at one. Comments in
the manifest identify the reviewed examples and adaptations. In particular,
the bkde example uses faithful instead of the optional MASS dataset and the
nnet example fixes the sampling seed and disables optimizer progress output.

The runner builds a help index from source Rd pages, checks every alias against
the installed GNU index and compares the class, topic and page returned by
help(). It also compares one plain source title per package against the GNU
Rd database. The separate unstaged check reports missing help before indexing.
Indexed lookup does not demonstrate rendering or full-text search.

## Prepare help for a source package

Use a fresh staging copy of a trusted source package with DESCRIPTION and
man/*.Rd. With GNU Rscript on PATH, run

```sh
Rscript --vanilla scripts/stage_source_help.R /path/to/library/package
```

Include the generated help/AnIndex with the package files when provisioning
the library. The command refuses to overwrite an existing help directory.
It uses GNU tools::parse_Rd to read static UTF-8 top-level aliases. It does
not run package code, evaluate Rd expressions or install an Rd database.
Packages that depend on custom macros, conditional aliases, dynamically
generated topics or nested documentation directories need a full install.

See scripts/everyday_analysis_sessions.py for separate workflows covering
declared dependencies, registered native providers and Wasm.
