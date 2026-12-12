# Rport compatibility review

The browser build can run the supported R examples locally. Keep the release
label experimental. A successful demo does not establish compatibility with a
user's package, data import path, graphics device, or untrusted code.

## Measured scope

The [Linux checkpoint](https://github.com/bernaferrari/R-rust/actions/runs/48975172990)
at `6024fc0e9ca86fab5c00b92d53df7c64e8bec1cb` captured all 85 entries in
the exact comparison inventory. The 15 curated controls in that inventory
passed. Of the 70 whole GNU R scripts, 29 passed, 11 produced different output
and 30 were skipped. The strict verdict was false. The inventory is separate
from the larger [local fixture suite](capability-evidence.md). Adding the two
counts would double count evidence.

| Area | Evidence and limit |
| --- | --- |
| Evaluator and packages | The differing whole scripts include `classes-methods.R` and `reg-tests-1a.R` through `reg-tests-1d.R`. Preserve the original scripts when testing S4 dispatch, library paths, diagnostics and serialization. Check bytecode directly because interpreting the saved source can mask an unsupported instruction. |
| Statistics and host behavior | The remaining differences are in `d-p-q-r-tests.R`, `datetime2.R` through `datetime4.R`, `demos.R` and `iconv.R`. Timings, addresses and system library metadata occur in the transcripts. A difference of that kind does not clear later output in the same file. |
| Random numbers | [The default generator](../tests/conformance/cases/534_mersenne_twister_default_stream.R) and [generator changes](../tests/conformance/cases/1223_random_kinds.R) have distinct probes. The latter exercises seven uniform generators, five normal generators, state restoration and sampled draws. These checks do not prove every distribution or every input. |
| Native extensions | [The resolver inventory](gnu-r-api-inventory.md) records package, interface and arity. A resolved registration says nothing about the effects of calling it. Require a behavioral probe for each advertised workflow. Arbitrary shared libraries from CRAN cannot be loaded into the browser build. |
| Browser | [Worker tests](../website/tests/runtime-memory-regex.spec.ts) exercise actual Wasm, resource refusal and session recovery. Run those tests on the built site as well as the development server for any advertised release path. Native filesystem and process behavior do not carry over to the browser. |
| Android | Verify the generated Kotlin interface against the Rust source, package the real JNI library, and exercise recovery across activity recreation. An emulator can check focus, button labels and keyboard input. Spoken announcements and usability still require assistive technology testing. |
| Memory and safety | The [safe API audit](safe-api-audit.md) covers the public interface. Keep runtime quotas, cancellation and isolation separate. A session can reject an oversized result without accounting for every allocation in the renderer or regex engine. Do not treat an embedded session as a sandbox for untrusted programs. |

For a release, publish the commit, target, artifact hashes and observed
outcomes together. Preserve skipped and differing scripts in the report. The
[upstream dispositions](../tests/upstream-r/dispositions.tsv) describe what
the project intends to support. A release decision needs the actual results
from that revision.
