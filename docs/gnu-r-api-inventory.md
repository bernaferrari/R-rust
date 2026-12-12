# GNU R API inventory evidence

Generate a namespace and native-registration census with the pinned oracle:

```sh
python3 scripts/generate_gnu_r_census.py /tmp/gnu-r-census
```

The output directory must be new or empty. Optional package arguments select a
smaller scan. `--runtime` selects an installation; the existing oracle validator
checks its manifest marker and runtime version before reflection runs.
`provenance.json` records that validation mode, the manifest, launcher and census
script hashes, build profile, selected packages, exit status, and output hashes.
The raw R census records a declared commit without authenticating it; use the
Python entry point to obtain the validated installation metadata.

An incomplete scan exits unsuccessfully and preserves its tables and issues.
Pure R namespaces without a DLL table are valid. Active bindings are recorded
without invocation, and package initialization failures remain explicit.

At the pinned `bac583951b728e97b9786804d3b4081f0fe18df5` installation, the full
selected-package scan records 5,875 function bindings and 512 native
registrations. It remains incomplete: the base `.Library.site` active binding
is not forced, and this installation cannot load Tcl/Tk. The three pure R
namespaces `compiler`, `datasets`, and `stats4` scan successfully with zero
issues. The pinned build omits recommended packages, so neither result inventories
the complete GNU distribution.

Port registration evidence is a separate boundary. The historical native admission fixture
`owning_native_external_payload_metadata_matches_independent_gnu_registry`
reconciled 107 independent GNU External entries against the pre-split Rust resolver.
It checks the fixed or variadic payload metadata of all 66 resolved entries.
Unresolved entries are not counted as passing invocations. Some resolved graphics
entries still use incomplete handlers; matching arity does not establish their
behavior.

The namespace tables leave implementation, behavior, and safety unclassified.
Completion requires joining actual resolver results and independent behavior
evidence for each relevant option, execution path, and target. Primitive/internal
tables, public headers, conditional registrations, S4 tables, package assets,
and packages absent from this oracle profile also need separate reconciliation.
These limits are recorded in the generated metadata; function or driver counts
do not give a defensible completion percentage.

## Joining native resolver evidence

After exporting the actual Rust resolver inventory, join it to the validated
census without invoking any native handlers:

```sh
python3 scripts/join_gnu_r_api_evidence.py CENSUS_DIR RESOLVER_DIR NEW_JOIN_DIR \
  --source-root COMPILED_SOURCE_SNAPSHOT
```

The importer validates the pinned manifest commit, manifest digest, oracle build
profile, and every recorded census file digest, including the binary inventories.
It retains incomplete namespace evidence and copies the census issue table.
A completed join can contain unsupported native rows and an incomplete census.
The destination must be new or empty; validation failures publish no report.

`RESOLVER_DIR/resolver.tsv` uses these exact eight columns, in this order:

| Column | Meaning |
| --- | --- |
| `dll` | Exact captured DLL scope passed to the package-scoped resolver |
| `interface` | Requested census interface: `.C`, `.Fortran`, `.Call`, or `.External` |
| `name` | Exact captured routine name |
| `num_parameters` | Captured GNU registration arity, with `-1` meaning variadic |
| `resolver_status` | `resolved` or `unsupported` |
| `actual_interface` | Actual descriptor interface, also permitting distinct `.External2` |
| `actual_arity_kind` | `fixed` or `variadic` |
| `actual_num_parameters` | Actual fixed arity, or `-1` for variadic |

Unsupported rows must leave the last three columns empty. Every captured
`(dll, interface, name)` key must appear exactly once. Missing, extra, duplicate,
or relabelled requested keys are errors. Contradictory descriptor metadata,
such as a fixed arity labelled variadic, is also rejected. Genuine differences
between requested GNU metadata and consistent Rust descriptor metadata remain
explicit in `native_routines.csv` and `resolver_mismatches.csv`.

GNU's reflected `.External` registration group does not distinguish `.External2`.
An actual `.External2` descriptor is preserved and labelled
`external_family_only`; this establishes no equivalence between their calling
conventions. Registration arity is distinct from the handler's Rust/C signature.

The resolver's schema-1 `provenance.json` binds `resolver.tsv`, `probe.log`, the
census native table and provenance, and the oracle manifest by SHA-256. It also
records the actual source revision, dirty-state boolean, all recorded source
file hashes, compiler version, command, successful exit status, target, build
profile, flags, default features, and compiled binary hash. The source snapshot
must cover the workspace Cargo files and every relevant workspace Rust/Cargo
input. All recorded source files are rechecked, including any captured build configuration.
`--compiled-artifact PATH` additionally rechecks a retained binary; without that
option, its digest remains a recorded identifier, explicitly marked as not
rechecked. Dependency sources are not a complete build attestation.

Output provenance includes the joiner script digest and deterministic data-file
digests. Identical inputs and source snapshot produce identical output bytes.
Hashes establish integrity and identity against the supplied manifest and
producer metadata; they are not signatures and cannot prove that fabricated
resolver evidence came from an execution. The actual producer and its completed
probe log remain part of the evidence chain.

The actual package-scoped resolver export at source `fd015216` reconciles all
512 captured registrations: 297 descriptors resolve and 215 remain unsupported.
There are no reflected interface-family/arity mismatches; 14 `.External2`
descriptors retain the family-only caveat. All 5,875 function bindings remain
`not_probed`. Resolved entries keep implementation `unclassified`, behavior
`not_tested`, and safety `not_assessed`; options and targets also remain untested.
The report explicitly sets `full_gnu_r_parity` and inventory-completeness flags
false. These are registration counts, not behavior results or a completion score.

Run the importer admission tests separately:

```sh
python3 -m unittest scripts.tests.test_join_gnu_r_api_evidence -v
```

Those tests deliberately use synthetic resolver/census fixtures. They exercise
integrity rejection, source and compile metadata, scoped keys, mismatches,
unsupported rows, transactional output, and reproducibility. They provide no
runtime or GNU behavior proof.

## Reproducing the Rust resolver inventory

The exporter starts an R session and loads the bundled grid and splines
namespaces. It enumerates the installed providers, checks each DLL reference
and authenticates each routine address against its original namespace binding.
This includes base registrations outside package init tables. A declaration
missing from the active namespaces stays unsupported even if it appears in a
source table. Resolution alone establishes neither behavior nor ABI safety.

Generate the resolver artifact directly from a validated census:

```sh
python3 scripts/generate_rust_native_inventory.py CENSUS_DIR NEW_RESOLVER_DIR \
  --source-root RPORT_SOURCE --manifest oracle/r-oracle.json \
  --target-dir EXISTING_AGENT_TARGET --timeout 600
python3 scripts/join_gnu_r_api_evidence.py CENSUS_DIR NEW_RESOLVER_DIR NEW_JOIN_DIR \
  --source-root NEW_RESOLVER_DIR/source
```

`--source-root` defaults to this checkout. `--target-dir` is optional: leaving it
out preserves the caller's `CARGO_TARGET_DIR` and Cargo configuration. Compiler
flags, toolchain selection and profile settings are inherited without changes.
The timeout must be positive and finite; its default is 600 seconds. The existing
`run_parity_case.py` runner owns the POSIX process group and deadline cleanup.
The producer reuses the target directory. Census names are lookup keys only.
The exporter never executes a routine on the basis of a census row.

The producer authenticates all census inputs, writes the exporter's exact four
input columns, and runs only the ignored
`native_inventory_export::export_native_registration_inventory`
test through the selected source checkout's `scripts/cargo_dev.sh`. It requires
successful process completion, exactly one completed one-test footer, the exact
census row count, a Cargo JSON test-executable artifact, and a complete,
consistent resolver table. Missing, extra and duplicate keys are failures.
Unsupported keys remain explicit rows. These checks do not exercise handlers.

The fresh output retains `census-input.tsv`, `resolver.tsv`, `probe.log`, and
`source/`. `provenance.json` is published only after checking that the source
bytes, revision, dirty state, Cargo configuration, compiler selection, wrapper,
producer, deadline helper, executable and exporter input stayed unchanged.
Failed builds, incomplete runs and timeouts retain logs and `failure.json` with
`execution_complete: false`; they publish no completed provenance. A timeout
also retains the runner's marker. Invalid input admission can fail before the
output directory is created.

The source archive includes workspace Cargo files, every crate manifest and
Rust input under `crates/`, embedded assets under `crates/r-base/src/assets/`, available workspace Cargo configuration and Rust
toolchain selectors. Existing ancestor/Cargo-home configurations are hashed
separately. The profile records actual Cargo artifact features and compiler
profile, the selected target, inherited build environment and configuration
hashes. The `flags` list records inherited `CARGO_ENCODED_RUSTFLAGS` or
`RUSTFLAGS`; it does not flatten additional configuration/target-specific flags.
The retained configuration identities and environment describe those settings.
This is an integrity record, not a hermetic dependency or compiler attestation.

Run the producer's tooling admission cases with:

```sh
python3 -W error::ResourceWarning -m unittest \
  scripts.tests.test_generate_rust_native_inventory -v
```

These tests use an explicitly fake build tool. They prove rejection of changed
sources, altered input, incomplete/duplicate footers, absent/malformed artifacts,
resolver key inconsistencies and timeouts, and preservation of inherited
settings. They make no GNU or Rust runtime behavior claim. A genuine producer
run and its actual exporter footer are required for runtime registration evidence.

The reproducible producer has completed against the clean immutable source
`fd015216e5d6659f7386618d0978af6c37e0738f`: its real exporter reports one passing
test, no failures or ignored tests, and all 512 captured rows. A subsequent join
rechecks the retained executable hash and reconciles 297 resolved registrations,
215 unsupported registrations and zero metadata mismatches. It retains all
5,875 unprobed function bindings and the incomplete namespace-scan evidence.
The 45 separate producer/join tooling tests pass in 5.489 seconds; their fake
build-tool cases remain distinct from this genuine registration run.


## Refreshed main registration snapshot

The genuine exporter completed against clean main
`b3dd29a3a2e0743f5c4fd241c84dfb5eaeabd5d5`: one passing test, no failures or
ignored tests, and all 512 captured registrations. The producer retains and
checks 762 compiled-source inputs. The join rechecks the exact compiled
executable and resolves 302 entries, leaving 210 unsupported, with zero
reflected interface-family or arity mismatches. Fourteen `.External2`
descriptors retain the census family-only caveat.

Five entries have newly resolved descriptors since the earlier snapshot:
`stats::.C(HoltWinters)`, `stats::.C(multi_burg)`, and the stats Fortran
registrations `pppred`, `stl`, and `supsmu`. This exporter invokes no handlers;
these changes are registration evidence, with behavior and safety still
unclassified by this report. All 5,875 function bindings remain unprobed, the
namespace census remains incomplete, and full GNU R parity remains false.

The existing generation and join commands reproduce this snapshot using the
pinned full census and this immutable source revision. Subsequent development
requires another source-bound export; these counts do not describe every later
commit or provide a completion percentage.

## Joining selected public workflows to execution

The [public-workflow execution receipt](ci-checkpoints/public-workflows-d339e355.json)
uses namespace and binding names as inventory keys and resolves methods, structure,
deparse and dput entries to their public wrappers, implementations, tested options
and edge cases, target profiles and last verified source. Each execution check
retains its raw-log hash. The native and portable package suites and production
Chromium run execute those operations through public constructors.

This is a partial execution join. It does not classify an untested inventory name
as passing. The enclosing `structure.R` strictly passes; `eval-etc.R` completes but
still differs from GNU output. Its remaining semantic and printing differences,
and the separate internal dput routing gap, remain explicit in the receipt.

The later [5483fec6 execution join](ci-checkpoints/utils-console-5483fec6.json)
links original utils console/progress-bar calls, base close and binning wrappers,
print-gap behavior and the stats seasonal ARIMA0 workflow to implementations,
options, exact GNU fixtures, native/portable profiles and the verified source.
Its complete selected native suite passes 54 tests; 13 production Wasm contracts
pass in two fresh sessions, and all 60 local Chromium tests pass on the same
production runtime. This remains a partial join. The same receipt records
the enclosing driver failure at unsupported `C_mtext` and the independent ARIMA0
AR1 CSS coefficient mismatch, rather than treating namespace presence as passing.

The [b5f9f8a5 public-family execution join](ci-checkpoints/repetition-compiled-calls-b5f9f8a5.json)
links base repetition, vector growth and unserialize, utils fixed-width input, and
compiler calls to their actual wrappers and execution paths. It records argument
admission, reflection, typed tails, original compiled expressions, GC and cached
promise evaluation, together with native/portable and production Wasm targets.
Six unchanged original cases pass strict pinned GNU comparison; 19 public Wasm
contracts pass in two fresh sessions and the original Chromium suite passes60/60.
The independent complete inventory at1d remains1086 pass/95 fail. This partial
join does not declare all options or unexecuted inventory entries passing.

The [6a2fd0b1 condition and methods execution join](ci-checkpoints/conformance-browser-6a2fd0b1.json)
connects the original base condition wrappers and methods queries to the complete
1181-case conformance report, real public constructor tests, and unchanged whole
`reg-S4.R` driver. Each entry records its implementation, tested calls, source,
profile, and remaining limits. The warm Wasm S4 allocation failure and incomplete
GC-torture run are explicit; native success does not establish those contracts.

The [e640 namespace and summary execution join](ci-checkpoints/conformance-browser-e64082fc.json)
resolves `utils::methods`, `utils::getS3method`, `methods::.S4methods`, namespace
export lookup, and the original data-frame/matrix summary and formatting closures
to real public constructors, implementation paths, options, and source-bound
execution reports. Original methods-registry case284 now passes in the complete
1181-case run. All 68 selected native public tests and 27 production Wasm
contracts in two sessions pass. Whole `reg-S4.R`, `eval-etc.R`, and `structure.R`
pass strict GNU comparison. This remains a partial execution join: Linux browser
50/10 failures, local59/1, incomplete workspace, and the 92 conformance failures
are preserved. The subsequent startup repair is attributed to its own source.

The [bfca startup receipt](ci-checkpoints/namespace-startup-bfca2d4c.json) links
`getNamespaceInfo(package, "S3methods")` to captured portable metadata and one
native construction per namespace. Both public policies exercise the original
six-package dimensions, registered lazy methods and full GC. It retains measured
before/after module hashes, native gates, all60 local browser tests and nine
unchanged repeated gallery/editor/FFT flows. The independently authenticated
[bfca Linux receipt](ci-checkpoints/conformance-browser-bfca2d4c.json) records
68 selected native passes, both S4 passes, 28 production Wasm contracts in two
sessions and Chromium59/1: only the original FFT90-second deadline fails.
All1181 conformance cases and85 upstream workloads are accounted for; counts
remain1089/92 and whole17/22/31 plus curated15/0. Full workspace remains incomplete.

The [2288 print and compiled-dots execution join](ci-checkpoints/base-print-compiled-dots-2288ff7f.json)
connects the original base print closures, formatting and `compiler::cmpfun`
to their implementations and complete GNU-captured public workflows. It records
method/source identity, missing values, row labels, print windows, lazy forwarded
arguments, tags, missingness, call attribution and collecting callbacks. Both real
public constructor policies pass; 31 production Wasm contracts pass in each of
two fresh sessions, and all60 local Chromium tests plus nine repeated gallery/editor/FFT
flows pass. Native namespace/interpreter/compiler regressions and Clippy pass.
This remains a partial join: whole `print-tests.R` and same-source Linux execution
are pending, and the recorded Node timings are not hard browser deadline proof.

The [640 portable export execution receipt](ci-checkpoints/portable-export-startup-640966a2.json)
connects `loadNamespace`, `library`, and namespace export lookup to checked typed
binding in `library/portable_package/owned.rs`, retaining original lazy objects,
exports and hooks. Both constructor policies pass69 selected Linux public tests
and both S4 tests;31 production Wasm contracts pass in two fresh sessions.
All61 Linux Chromium tests pass, including original methods, sunflower and FFT
flows. The actual public browser reset test checks original namespace, print and
compiled-dots fixtures and absence of an earlier global marker after worker
replacement. Local reset repetitions pass three times alongside nine repeated
original gallery/editor/FFT flows. Explicit-empty browser policy and original
budgets remain intact. This is a partial execution join: complete640 conformance
and upstream reports and repeated-Linux deadline reliability are separate.

The [complete640 inventory join](ci-checkpoints/conformance-browser-640966a2.json)
authenticates every producer against a clean frozen source checkout and links
original print/compiler public wrappers to native, Wasm and actual-reset browser
execution. It records1090 conformance passes and91 failures,17 whole-driver
passes/22 failures/31 skips and all15 curated passes. Original388 is the only
conformance status change versusbfca. All61 Linux browser cases pass. Full
workspace execution fails at the stale JIT dots fixture; later tests remain
unexecuted. The later print-driver repair has separate evidence.


The [d684 print workflow join](ci-checkpoints/vector-print-workflow-d6844517.json)
links public print/default/Date and compiler workflows to their implementation
paths, tested options and exact source fingerprint. All73 selected native tests,
25 print unit tests,33 production Wasm contracts in two fresh sessions,61 local
Chromium cases and three extra actual-reset repetitions pass. The complete
unchanged GNU `print-tests.R` driver matches strictly under both constructor
policies. Explicit limits/digits, missing values, nested S3 callbacks, collecting
callbacks, caught errors, sink order and original-owner cleanup have independent
GNU fixtures. The [complete d684 Linux join](ci-checkpoints/conformance-browser-d6844517.json)
authenticates all six conformance and five upstream producers:1090pass/91fail,
18pass/21fail/31skip whole drivers,15curated passes,73selected native passes,
33production contracts in eachof two fresh sessions, and61Chromium passes.
The unchanged whole `print-tests.R` newly passes versus640. Debug workspace
execution progresses past JIT but hits35-minute budget during a later bytecode
target; later targets and UniFFI remain unverified. At this exact source a
separate public `prmatrix` probe fails despite its translated helper unit passing.

The [a43 public matrix execution join](ci-checkpoints/prmatrix-workflow-a43a20e9.json)
resolves that public gap through original GNU `base::prmatrix` and
`base::as.matrix.default` closures and the actual internal handler. It joins
`base::as.matrix`, `base::data.matrix`, `base::array` and `base::format.data.frame`
to their shared implementations,75independently captured GNU cases, tested
options and edges, profiles, exact16-file source fingerprint and verified commit.
Labels, missing values, coercion warnings/calls, errors, compiled calls, visibility,
vector names, matrix/array dimensions, automatic and explicit rownames, formatting
with collecting callbacks, connection output and error recovery are exercised.
An enclosing-driver failure exposed formatted rownames retaining the automatic
flag; the repaired whole `print-tests.R` now matches strictly under both policies.
All76selected native tests,25print units,34production contracts in eachof two
fresh sessions,61Chromium cases and three extra real-reset repetitions pass.
Actual browser reset includes six original GNU fixtures. This is a partial join
of demonstrated behavior, with original budgets and constructor policies retained;
it does not promote presence hints or unresolved registrations to passing behavior,
or replace the latest complete d684 inventories.

## Measuring namespace bindings and scoped behavior

Use a fresh census directory from the pinned generator above. Supply the
native conformance executable and the optimized runtime directory produced
by the website build. The output path must be new.

```sh
python3 scripts/probe_namespace_bindings.py /tmp/gnu-r-census \
  --runner /path/to/native-r --wasm-dir target/website-runtime \
  --output /tmp/rport-binding-results
```

The probe rechecks the pinned Rscript launcher, census digests, and Binaryen
receipt. Each batch starts fresh GNU R, native and Node Wasm sessions. Direct
lookups disable inheritance. Re-exports such as graphics::plot instead use
getExportedValue. The GNU result must agree with the original reflection
before a row can be published. A failed package load is recorded as
`unavailable`. A missing binding is `absent`. Failures forcing an existing
binding are `lookup_error`. The remaining rows distinguish `same_type` from
`different_type`. A primitive and a closure can implement the same operation
while differing in type.

In functions.csv, behavior_fixtures links the primary binding to reviewed
cases in behavior/behaviors.csv by fixture path. Each case records its input
hash, scope, target, exit status, and output files. Only the exact comparisons
labelled verified establish behavior for that input on that target. Unlisted
operations and options remain untested. The original census status columns
are preserved. The behavior suite also runs independently with
`scripts/probe_namespace_behaviors.py` and the same three named arguments.
Neither report infers correctness from the number of bindings. The native
registration join remains a separate report.

## Primitive lookup and internal names

Run the following with the same native runner and optimized Wasm package used
for the namespace probe. Choose a fresh output directory.

```sh
python3 scripts/probe_primitive_bindings.py --runner /path/to/native-r \
  --wasm-dir target/website-runtime --output /tmp/primitive-bindings
```

The pinned oracle supplies the names and types for `primitives.csv`. Each
target resolves the names through `.Primitive`. A `special` result identifies
a function that receives its arguments unevaluated. A `builtin` result for
that name counts as a type mismatch, even when both lookups succeed.

The separate `internals.csv` records the union of the three advertised
internal tables. Rport enumerates names with a primitive ID or a direct
internal handler, restricted to the pinned public inventory. Internal
helpers specific to Rport stay private. Enumerating the table never invokes
a handler. A name can have a registered handler with incomplete behavior,
so the table leaves dispatch and behavior unverified. The accompanying
`provenance.json` records the input hashes and per-target differences.
