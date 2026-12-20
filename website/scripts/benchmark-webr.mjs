// Standalone, local browser comparison. See docs/performance.md for setup.
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { cpus } from "node:os"
import { fileURLToPath } from "node:url"
import { brotliCompressSync, constants } from "node:zlib"
import { chromium } from "@playwright/test"

const target = new URL("../../target/", import.meta.url)
const webR = new URL("bench-webr/node_modules/webr/", target)
const manifest = await readFile(new URL("package.json", webR), "utf8").catch(
  (error) => {
    if (error.code !== "ENOENT") throw error
    throw new Error(
      "Install the benchmark dependency first. See docs/performance.md#rove-and-webr-in-chromium."
    )
  }
)
const { version } = JSON.parse(manifest)
const roots = {
  full: new URL("website-runtime/", target),
  slim: new URL("website-runtime-slim/", target),
  webr: new URL("dist/", webR),
}
// Compare just the core modules under identical settings. Separate webR
// libraries are reported individually and never added to its core size.
if (process.argv.includes("--sizes")) {
  for (const [name, file] of [
    ["full", "r_wasm_bg.wasm"],
    ["slim", "r_wasm_bg.wasm"],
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
let setup = `
  j <- as.double(seq_len(100000))
  x <- ((j * j + 31 * j) %% 65537) / 32768 - 1
  A <- matrix(x[1:36864], nrow = 192)
  B <- matrix(x[36865:73728], nrow = 192)
  S <- crossprod(A) + diag(192)
  b <- x[1:192]
  predictor <- x[1:1000]
  response <- 3 + 2 * predictor + x[1001:2000]
  X <- cbind(1, predictor)
  U <- matrix(x[1:16000], ncol = 16)
  "ready"
`
const cases = [
  ["x * x + 2 * x + 1", 12],
  ["coef(lm(response ~ predictor))", 5],
  ["A %*% B", 4],
  ["crossprod(A)", 6],
  ["solve(S, b)", 4],
]

if (process.argv.includes("--extended")) {
  cases.push(
    ["unique(x)", 1],
    ["order(x)", 3],
    ["sort(x)", 3],
    ["quantile(x)", 3],
    ["lm.fit(X, response)$coefficients", 5],
    ["qr(U)$qr", 3],
    ["dist(U)", 1],
    ["solve(S, b, tol = 0)", 4],
    ["eigen(S, symmetric = TRUE, only.values = TRUE)$values", 1],
    ["fitted(loess(response ~ predictor))", 1]
  )
}

// Keep the default workload unchanged. Prepare the frame once, outside
// the measured fits, and exercise both numeric and general formula paths.
if (process.argv.includes("--models")) {
  setup += `
    x2 <- x[3001:4000]
    x3 <- x[4001:5000]
    df <- data.frame(response, predictor, group = factor(rep(c("a","b"), 500)))
    "ready"
  `
  cases.push(
    ["coef(lm(response ~ predictor, data = df))", 5],
    ["coef(lm(response ~ predictor + x2 + x3))", 5],
    ["coef(lm(response ~ group + predictor, data = df))", 3],
    ["coef(lm(response ~ log(predictor + 2)))", 4],
    ["coef(lm(response ~ predictor, weights = predictor + 2))", 4]
  )
}

const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  const timeout = setTimeout(
    () => page.close({ reason: "Benchmark timed out after 120 seconds" }),
    120_000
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
    async ({ setup, cases }) => {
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
        full: rove("full"),
        slim: rove("slim"),
        webr: (code) => runtime.evalRString(code),
      }
      for (const run of Object.values(engines)) {
        if ((await run(setup)) !== "ready") throw new Error("Setup failed")
      }
      const rows = []
      for (const [expression, count] of cases) {
        const code = `for (i in 1:${count}) y <- ${expression}
                    sprintf("%.15g", sum(y))`
        const names = Object.keys(engines)
        const samples = { full: [], slim: [], webr: [] }
        const answers = []
        // Rotate first position, warm up three times and keep nine batches.
        for (let i = 0; i < 12; i++) {
          for (const name of names) {
            const start = performance.now()
            const answer = await engines[name](code)
            const elapsed = performance.now() - start
            answers.push(answer.trim() ? Number(answer) : NaN)
            if (i >= 3) samples[name].push(elapsed / count)
          }
          names.push(names.shift())
        }
        const medians = Object.fromEntries(
          names.map((name) => [name, samples[name].sort((a, b) => a - b)[4]])
        )
        const checks = []
        for (const name of names) {
          const result = await engines[name](
            'v <- as.double(y); paste(length(v), sprintf("%.15g", sum(v * v)), sprintf("%.15g", sum(seq_along(v) * v)))'
          )
          checks.push(result.split(" ").map(Number))
        }
        rows.push({ expression, medians, answers, checks })
      }
      return rows
    },
    { setup, cases }
  )

  function matches(x, reference) {
    return (
      Number.isFinite(x) &&
      Math.abs(x - reference) <= 1e-8 * Math.max(1, Math.abs(reference))
    )
  }
  console.log(
    "| R expression | Full (ms) | Slim (ms) | webR (ms) |\n| --- | ---: | ---: | ---: |"
  )
  for (const { expression, medians, answers, checks } of rows) {
    assert.ok(
      answers.every((x) => matches(x, answers[0])),
      expression + " sum mismatch"
    )
    assert.ok(
      checks.every(
        ([n, norm, weighted]) =>
          n > 0 &&
          n === checks[0][0] &&
          matches(norm, checks[0][1]) &&
          matches(weighted, checks[0][2])
      ),
      expression + " length, sum of squares or position-weighted sum mismatch"
    )
    const times = [medians.full, medians.slim, medians.webr]
      .map((ms) => ms.toFixed(2))
      .join(" | ")
    console.log(`| \`${expression}\` | ${times} |`)
  }
} finally {
  await browser.close()
}
