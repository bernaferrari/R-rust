import { ArrowUpRight } from "lucide-react"
import inventory from "@/compatibility-inventory.json"
import { pageHref } from "@/pages"

const contracts = [
  [
    "Language & data",
    "Vectors, data frames, functions, control flow, and a tested subset of imported GNU bytecode: constants, argument lookup, conditional branches, arithmetic and comparisons, guarded math operations, bounded for loops, calls with named, lazy and literal arguments, and enclosing-scope assignment.",
    "Bytecode/compiler execution and serialization, full S3/S4 dispatch, evaluator edge cases, and locale behavior remain incomplete.",
  ],
  [
    "Statistics",
    "Seeded random distributions, FFT and column-wise mvfft, real QR decomposition with rank detection and Q/R factor extraction and Q/transpose-Q application, linear algebra with faer, LOESS fitting and prediction, and vector Pearson/Spearman correlation.",
    "Test coverage varies by function, input class and options. Check the workflow evidence for the combination you plan to use.",
  ],
  [
    "Graphics",
    "Base plots, logarithmic abline coordinates, grid viewports, primitive grob geometry edits, mathematical labels, portable PNG output with Vello, and plot layers retained between console commands.",
    "Advanced grid editing and units, device lifecycle, logarithmic axes, patterns/masks, and exact GNU R font typography remain incomplete. The website uses the CPU renderer; GPU integration is a separate API.",
  ],
  [
    "Packages",
    "Bundled base, stats, graphics, and datasets libraries, plus pure-R source packages and installed GNU lazy-load (.rdx/.rdb) databases through the virtual filesystem.",
    "Arbitrary native C/Fortran CRAN binaries and dynamic shared libraries are not supported in the browser.",
  ],
  [
    "Embedding",
    "Owned Rust values, session handles, Wasm workers, and Swift/Kotlin bindings.",
    "Embedding APIs are experimental. Native CRAN extensions are unsupported in Rove for Android.",
  ],
] as const
export default function CompatibilityPage() {
  return (
    <article className="compatibility-page">
      <div className="compatibility-summary">
        <h2>What you can run in Rove</h2>
        <p>
          Rove uses R.rs, an experimental R runtime. Start with the examples or
          check the workflow evidence before moving an analysis from GNU R.
        </p>
        <a className="text-link" href={pageHref("examples")}>
          Explore working examples <ArrowUpRight size={16} />
        </a>
      </div>
      <section className="compatibility-summary">
        <h2>R on Android</h2>
        <p>
          The native app runs R.rs on your device through Kotlin bindings. Open
          scripts and project folders, import local tables and inspect objects
          in the same session. Run your script again after restarting to
          recreate its objects.
        </p>
        <a className="text-link" href={pageHref("android")}>
          Explore Rove for Android <ArrowUpRight size={16} />
        </a>
      </section>
      <div className="contract-list">
        {contracts.map(([name, supported, limits]) => (
          <section key={name}>
            <h2>{name}</h2>
            <p>{supported}</p>
            <p>
              <strong>Still to do.</strong> {limits}
            </p>
          </section>
        ))}
      </div>
      <section className="compatibility-summary">
        <h2>How R.rs compares to webR</h2>
        <p>
          <strong>R.rs</strong> runs natively on Android and compiles to
          WebAssembly for the browser. Rove uses the same Rust code for
          statistics and linear algebra on both platforms and renders plots with
          Vello CPU.
        </p>
        <p>
          The standard browser build includes modeling, plots and file export.
          Apps that need the offline base R manual or package maintenance tools
          can use{" "}
          <a href="https://github.com/bernaferrari/R-rust/blob/main/website/README.md#rrs-extended">
            R.rs Extended
          </a>
          .
        </p>
        <p>
          <strong>webR</strong> runs GNU R in WebAssembly. It has broader
          package support, including{" "}
          <a href="https://docs.r-wasm.org/webr/latest/packages.html">
            packages compiled for webR
          </a>
          . Check package availability before choosing a runtime.
        </p>
      </section>
      <section className="compatibility-summary">
        <h2>Runtime limits and test evidence</h2>
        <p>
          The interpreter, heap/GC, parser, statistics, graphics, host runtime,
          and Wasm boundary crates (<code>r-core</code>, <code>r-base</code>,{" "}
          <code>r-stats</code>, <code>r-graphics</code>,{" "}
          <code>r-graphics-engine</code>, <code>r-runtime</code>,{" "}
          <code>r-wasm</code>, <code>r-uniffi</code>) contain zero{" "}
          <code>unsafe</code> code, with <code>#![forbid(unsafe_code)]</code>{" "}
          enforced across core subsystems. The only <code>unsafe</code> blocks
          in the workspace are thin native <code>libm</code> and{" "}
          <code>libc::getrusage</code> FFI wrappers in <code>r-math</code> and{" "}
          <code>r-system-math</code>, which are not used on WebAssembly. The
          runtime is still experimental and should not be treated as a security
          sandbox for untrusted programs.
        </p>
        <p>
          The browser runs R in a worker with a 15-second console timeout (20
          seconds in the playground), a 64 MiB object arena budget, bounded
          result export, and a 256 MiB ceiling on Wasm linear memory. Console
          capture is limited to 1 MiB, and retained interactive graphics use a
          16 MiB accounting budget. Browser rendering and local AI models use
          separate memory; native applications must configure their own resource
          limits.
        </p>
        <p>
          The current test inventory has{" "}
          {inventory.curatedFixtures.toLocaleString("en-US")} curated
          comparisons and {inventory.packagesWithProbes} packages with selected
          probes. Of {inventory.wholeDrivers} whole upstream test files,{" "}
          {inventory.expectedPass} are expected to pass,{" "}
          {inventory.expectedFailures} are marked as expected failures, and{" "}
          {inventory.skipped} are skipped.
        </p>
        <p>
          Those counts come from the test plan. The compatibility inventory
          links to measured results by source revision and target, including
          historical results from earlier runtime versions.
        </p>
        <a
          className="text-link"
          href="https://github.com/bernaferrari/R-rust/blob/main/docs/capability-evidence.md"
        >
          Read test results by revision <ArrowUpRight size={16} />
        </a>
      </section>
    </article>
  )
}
