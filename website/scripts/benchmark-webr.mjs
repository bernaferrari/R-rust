// Standalone, local browser comparison. See docs/performance.md for setup.
import { readFile } from "node:fs/promises"
import { cpus } from "node:os"
import { fileURLToPath } from "node:url"
import { brotliCompressSync, constants } from "node:zlib"
import { cases, setup } from "./benchmark-cases.mjs"
import { chromium } from "@playwright/test"

const target = new URL("../../target/", import.meta.url)
const webR = new URL("bench-webr/node_modules/webr/", target)
const manifest = await readFile(new URL("package.json", webR), "utf8").catch(
  (error) => {
    if (error.code !== "ENOENT") throw error
    throw new Error(
      "Install the benchmark dependency first. See docs/performance.md#rrs-and-webr-in-chromium."
    )
  }
)
const { version } = JSON.parse(manifest)
const compareExtended = process.argv.includes("--compare-extended")
const profiles = compareExtended ? ["rrs", "extended"] : ["rrs"]
const roots = {
  rrs: new URL("website-runtime/", target),
  extended: new URL("website-runtime-extended/", target),
  webr: new URL("dist/", webR),
}
// Compare just the core modules under identical settings. Separate webR
// libraries are reported individually and never added to its core size.
if (process.argv.includes("--sizes")) {
  for (const [name, file] of [
    ...profiles.map((name) => [name, "r_wasm_bg.wasm"]),
    ["webr", "R.wasm"],
    ["webr", "libRblas.so"],
    ["webr", "libRlapack.so"],
  ]) {
    const input = await readFile(new URL(file, roots[name]))
    const output = brotliCompressSync(input, {
      params: {
        [constants.BROTLI_PARAM_QUALITY]: 11,
        [constants.BROTLI_PARAM_LGWIN]: 22,
        [constants.BROTLI_PARAM_SIZE_HINT]: input.length,
      },
    })
    console.log(
      name,
      file,
      input.length,
      "raw bytes,",
      output.length,
      "Brotli bytes"
    )
  }
}
const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  const seconds = process.argv.includes("--workloads") ? 300 : 120
  const timeout = setTimeout(
    () =>
      page.close({ reason: `Benchmark timed out after ${seconds} seconds` }),
    seconds * 1000
  )
  page.on("close", () => clearTimeout(timeout))
  // Keep both engines and webR's libraries local, including worker requests.
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== "http://localhost") return route.abort()
    if (url.pathname === "/")
      return route.fulfill({
        contentType: "text/html",
        body: "<!doctype html>",
      })
    const [, name, ...parts] = url.pathname.split("/")
    if (
      !Object.hasOwn(roots, name) ||
      !parts.every((p) => /^[\w.-]+$/.test(p) && p !== "..")
    )
      return route.abort()
    const path = fileURLToPath(new URL(parts.join("/"), roots[name]))
    const contentType = /\.(wasm|so)$/.test(path)
      ? "application/wasm"
      : undefined
    return route.fulfill({ path, contentType })
  })
  await page.goto("http://localhost/")
  console.log(cpus()[0].model, "Chromium", browser.version(), "webR", version)

  const rows = await page.evaluate(
    async ({ setup, cases, profiles }) => {
      // Each engine stays in its own worker. Every request returns one R string.
      function rove(name) {
        const source = `
        import init, { WasmRSession } from "${location.origin}/${name}/r_wasm.js"
        const ready = init().then(() => new WasmRSession())
        onmessage = async ({ data }) => {
          try {
            postMessage({ value: (await ready).eval_string(data) })
          } catch (error) {
            postMessage({ error: error.message })
          }
        }
      `
        const worker = new Worker(
          URL.createObjectURL(new Blob([source], { type: "text/javascript" })),
          {
            type: "module",
          }
        )
        return (code) =>
          new Promise((resolve, reject) => {
            worker.onmessage = ({ data }) =>
              data.error ? reject(new Error(data.error)) : resolve(data.value)
            worker.onerror = (event) => reject(new Error(event.message))
            worker.postMessage(code)
          })
      }
      const { WebR, ChannelType } = await import("/webr/webr.js")
      const runtime = new WebR({
        baseUrl: location.origin + "/webr/",
        channelType: ChannelType.PostMessage,
      })
      await runtime.init()
      const engines = {
        ...Object.fromEntries(profiles.map((name) => [name, rove(name)])),
        webr: (code) => runtime.evalRString(code),
      }
      for (const run of Object.values(engines)) {
        if ((await run(setup)) !== "ready") throw new Error("Setup failed")
      }
      const rows = []
      for (const [expression, count] of cases) {
        let current
        try {
          const code = `for (i in 1:${count}) y <- ${expression}
                    sprintf("%.15g", sum(y))`
          const names = Object.keys(engines)
          const samples = Object.fromEntries(names.map((name) => [name, []]))
          const answers = Object.fromEntries(names.map((name) => [name, []]))
          // Rotate first position, warm up three times and keep nine batches.
          for (let i = 0; i < 12; i++) {
            for (const name of names) {
              current = name
              const start = performance.now()
              const answer = await engines[name](code)
              const elapsed = performance.now() - start
              answers[name].push(answer.trim() ? Number(answer) : NaN)
              if (i >= 3) samples[name].push(elapsed / count)
            }
            names.push(names.shift())
          }
          const medians = Object.fromEntries(
            names.map((name) => [name, samples[name].sort((a, b) => a - b)[4]])
          )
          const checks = {}
          for (const name of Object.keys(engines)) {
            current = name
            const result = await engines[name](
              `v <- as.double(y)
               n <- length(v)
               at <- if (n <= 128) seq_len(n) else 1 + floor((0:127) * (n - 1) / 127)
               paste(sprintf("%.15g", c(n, sum(v * v), sum(seq_along(v) * v), v[at])), collapse = " ")`
            )
            checks[name] = result.split(" ").map(Number)
          }
          rows.push({ expression, medians, answers, checks })
        } catch (error) {
          rows.push({ expression, failure: current + ": " + error.message })
        }
      }
      return rows
    },
    { setup, cases, profiles }
  )

  function matches(x, reference) {
    return (
      Number.isFinite(x) &&
      Math.abs(x - reference) <= 1e-8 * Math.max(1, Math.abs(reference))
    )
  }
  const engines = [...profiles, "webr"]
  const labels = { rrs: "R.rs", extended: "R.rs Extended", webr: "webR" }
  console.log(
    `| R expression | ${engines.map((name) => labels[name] + " (ms)").join(" | ")} |`
  )
  console.log(`| --- |${" ---: |".repeat(engines.length)}`)
  // Keep reporting independent rows after a failure, but never count an
  // exception or an output mismatch as a performance result.
  for (const { expression, medians, answers, checks, failure } of rows) {
    let issue = failure
    if (!issue) {
      const reference = checks.webr
      for (const name of engines) {
        if (!answers[name].every((x) => matches(x, answers.webr[0]))) {
          issue = name + " sum mismatch"
          break
        }
        const result = checks[name]
        if (
          result[0] <= 0 ||
          result[0] !== reference[0] ||
          result.length !== reference.length ||
          !result.every((x, i) => matches(x, reference[i]))
        ) {
          issue =
            name + " length, sum of squares, weighted sum or sample mismatch"
          break
        }
      }
    }
    if (issue) {
      process.exitCode = 1
      console.error(expression, issue)
      continue
    }
    const times = engines
      .map((name) => medians[name])
      .map((ms) => ms.toFixed(2))
      .join(" | ")
    console.log(`| \`${expression}\` | ${times} |`)
  }
} finally {
  await browser.close()
}
