// Standalone, local browser comparison. See docs/performance.md for setup.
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

// Work with common R objects, identical in each worker. Construct the
// inputs once so every timing measures the operation named in its row.
if (process.argv.includes("--workloads")) {
  setup += `
    numbers <- x[1:10000]
    ids <- seq_len(1000)
    key <- ids %% 20L
    groups <- factor(key)
    records <- data.frame(id=ids, key=key, value=predictor)
    lookup <- data.frame(key=0:19, weight=seq_len(20))
    text <- paste0("sample_", key, "_", ids)
    csv <- paste(c("id,key", paste(ids, key, sep=",")), collapse="\\n")
    flags <- as.integer(response > 3)
    recordsNew <- data.frame(predictor = predictor + 0.25)
    model <- lm(response ~ predictor)
    baseLoop <- function(z) {
      total <- 0
      for (a in z) total <- total + a * a
      total
    }
    "ready"
  `
  cases.push(
    ["sum(x)", 12],
    ["mean(x)", 12],
    ["sd(x)", 8],
    ["median(numbers)", 4],
    ["cor(U)", 3],
    ["cumsum(x)", 6],
    ["sqrt(abs(x))", 6],
    ["log1p(abs(x))", 4],
    ["ifelse(numbers > 0, numbers, 0)", 3],
    ["numbers[numbers > 0]", 5],
    ["match(numbers, numbers)", 2],
    ["duplicated(numbers)", 3],
    ["table(groups)", 3],
    ["tapply(predictor, groups, mean)", 2],
    ["rowsum(predictor, key)", 3],
    ["records[records$key < 5, ]$value", 4],
    ["aggregate(value ~ key, records, mean)$value", 1],
    ["merge(records, lookup, by = 'key')$weight", 1],
    ["read.csv(text = csv)$key", 1],
    ["grepl('^sample_1[0-9]_', text)", 3],
    ["nchar(gsub('[0-9]+', 'X', text))", 2],
    ["lengths(strsplit(text, '_', fixed = TRUE))", 2],
    ["as.integer(factor(text))", 2],
    ["baseLoop(predictor)", 2],
    ["vapply(abs(predictor), sqrt, 0.0)", 2],
    ["apply(U, 2, mean)", 2],
    ["colMeans(U)", 6],
    ["rowSums(U)", 6],
    ["chol(S)", 2],
    ["svd(U, nu = 0, nv = 0)$d", 1],
    ["Mod(fft(x[1:8192]))", 3],
    ["predict(model, newdata = recordsNew)", 3],
    ["coef(glm(flags ~ predictor, family = binomial()))", 1],
    ["coef(lm(response ~ predictor, subset = predictor > 0))", 2],
    ["dnorm(numbers)", 3],
    ["pnorm(numbers)", 3],
    ["unname(t.test(predictor)$statistic)", 2]
  )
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
        let current
        try {
          const code = `for (i in 1:${count}) y <- ${expression}
                    sprintf("%.15g", sum(y))`
          const names = Object.keys(engines)
          const samples = { full: [], slim: [], webr: [] }
          const answers = { full: [], slim: [], webr: [] }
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
          const checks = []
          for (const name of Object.keys(engines)) {
            current = name
            const result = await engines[name](
              `v <- as.double(y)
               n <- length(v)
               at <- if (n <= 128) seq_len(n) else 1 + floor((0:127) * (n - 1) / 127)
               paste(sprintf("%.15g", c(n, sum(v * v), sum(seq_along(v) * v), v[at])), collapse = " ")`
            )
            checks.push(result.split(" ").map(Number))
          }
          rows.push({ expression, medians, answers, checks })
        } catch (error) {
          rows.push({ expression, failure: current + ": " + error.message })
        }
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
  // Keep reporting independent rows after a failure, but never count an
  // exception or an output mismatch as a performance result.
  for (const { expression, medians, answers, checks, failure } of rows) {
    let issue = failure
    if (!issue) {
      const reference = checks[2]
      for (const [index, name] of ["full", "slim", "webr"].entries()) {
        if (!answers[name].every((x) => matches(x, answers.webr[0]))) {
          issue = name + " sum mismatch"
          break
        }
        const result = checks[index]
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
    const times = [medians.full, medians.slim, medians.webr]
      .map((ms) => ms.toFixed(2))
      .join(" | ")
    console.log(`| \`${expression}\` | ${times} |`)
  }
} finally {
  await browser.close()
}
