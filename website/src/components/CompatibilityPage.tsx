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
    "The runtime's implemented library surface and supported R source packages.",
    "Arbitrary CRAN packages, native extensions and serialized package data are not generally supported in the browser.",
  ],
  [
    "Embedding",
    "Owned Rust values, session handles, Wasm workers, and Swift/Kotlin bindings.",
    "APIs are experimental. Mobile host integration and platform-specific graphics need application-level work.",
  ],
] as const
export function CompatibilityPage() {
  return (
    <article className="compatibility-page">
      <div className="compatibility-summary">
        <h2>What you can run in Rove</h2>
        <p>
          Rove is an experimental Rust port of R. Start with the examples or
          check the workflow evidence before moving an analysis from GNU R.
        </p>
        <a className="text-link" href={pageHref("examples")}>
          Explore working examples <ArrowUpRight size={16} />
        </a>
      </div>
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
        <h2>Runtime limits and test evidence</h2>
        <p>
          The embedding API keeps raw interpreter objects out of host code.
          Internal unsafe code still needs wider auditing; bounded Miri and GC
          stress tests do not prove the entire interpreter sound.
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
