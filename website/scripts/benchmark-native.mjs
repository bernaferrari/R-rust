// Compare the same R calls in two warm native sessions, excluding startup,
// setup, parsing, result validation and printing from the measured batches.
import { spawnSync } from "node:child_process"
import { existsSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { cases, setup } from "./benchmark-cases.mjs"

const cli = fileURLToPath(
  new URL("../../target/release/r-host-cli", import.meta.url)
)
const script = [
  setup,
  ...cases.map(
    ([expr, count], index) => `
    tryCatch({
      for (round_id in 1:10) {
        start <- as.numeric(Sys.time())
        for (iteration in 1:${count * 4}) y <- ${expr}
        elapsed <- as.numeric(Sys.time()) - start
        if (round_id > 3) cat("TIME", ${index}, sprintf("%.12g", elapsed * 1000 / ${count * 4}), "\\n")
      }
      v <- as.double(y)
      n <- length(v)
      at <- if (n <= 128) seq_len(n) else 1 + floor((0:127) * (n - 1) / 127)
      cat("CHECK", ${index}, sprintf("%.15g", c(n, sum(v), sum(v*v), sum(seq_along(v)*v), v[at])), "\\n")
    }, error = function(e) cat("FAILED", ${index}, conditionMessage(e), "\\n"))
  `
  ),
].join("\n")

function run(binary, reference = false) {
  const { stdout, stderr, error, status } = spawnSync(
    binary,
    ["--vanilla", "-"],
    {
      // Match bytewise factor ordering and compare single-threaded BLAS.
      env: {
        ...process.env,
        LC_ALL: "C",
        OPENBLAS_NUM_THREADS: "1",
        OMP_NUM_THREADS: "1",
      },
      input: reference
        ? 'cat(R.version.string, sessionInfo()$BLAS, sep = "\\n")\n' + script
        : script,
      encoding: "utf8",
      maxBuffer: 4 * 1024 * 1024,
    }
  )
  if (
    error?.code === "ENOENT" &&
    reference &&
    !process.env.RSCRIPT &&
    binary === "Rscript" &&
    process.platform === "darwin" &&
    existsSync("/opt/homebrew/opt/r/bin/Rscript")
  ) {
    return run("/opt/homebrew/opt/r/bin/Rscript", true)
  }
  if (error?.code === "ENOENT") {
    throw new Error(
      reference
        ? "Install GNU R or set RSCRIPT to its Rscript executable."
        : "Build r-host-cli in release mode or set R_HOST_CLI to the binary."
    )
  }
  if (error) throw error
  if (stderr) console.error(stderr)
  if (status !== 0) throw new Error(`${binary} exited with ${status}`)
  if (reference) console.log(stdout.split("\n").slice(0, 2).join("\n"))
  const rows = cases.map(() => ({ times: [], check: [] }))
  for (const line of stdout.split("\n")) {
    const [tag, id, ...fields] = line.trim().split(/\s+/)
    if (tag === "TIME") rows[id].times.push(Number(fields[0]))
    if (tag === "CHECK") rows[id].check = fields.map(Number)
    if (tag === "FAILED") console.error(binary, cases[id][0], fields.join(" "))
  }
  return rows
}

const gnu = run(process.env.RSCRIPT || "Rscript", true)
const rust = run(process.env.R_HOST_CLI || cli)
console.log("| R expression | R.rs (ms) | GNU R (ms) | R.rs / GNU R |")
console.log("| --- | ---: | ---: | ---: |")
const ratios = []
let saved = 0
let extra = 0
let slowest
for (const [i, [expr]] of cases.entries()) {
  const ref = gnu[i].check
  const result = rust[i].check
  if (
    ![gnu[i], rust[i]].every(
      ({ times }) =>
        times.length === 7 && times.every((t) => Number.isFinite(t) && t > 0)
    ) ||
    !ref.length ||
    ref[0] <= 0 ||
    ref[0] !== result[0] ||
    ref.length !== result.length ||
    !ref.every(
      (v, k) =>
        Number.isFinite(v) &&
        Math.abs(v - result[k]) <= 1e-8 * Math.max(1, Math.abs(v))
    )
  ) {
    console.error(expr, "missing timing or result mismatch")
    process.exitCode = 1
    continue
  }
  const [a, b] = [rust[i], gnu[i]].map(
    ({ times }) => times.sort((x, y) => x - y)[3]
  )
  ratios.push(a / b)
  if (a < b) saved += b - a
  else extra += a - b
  if (!slowest || a / b > slowest.ratio) slowest = { expr, ratio: a / b }
  console.log(
    `| \`${expr}\` | ${a.toFixed(4)} | ${b.toFixed(4)} | ${(a / b).toFixed(2)}× |`
  )
}

if (slowest) {
  ratios.sort((a, b) => a - b)
  const mid = Math.floor(ratios.length / 2)
  const median = (ratios[mid] + ratios[ratios.length - 1 - mid]) / 2
  const faster = ratios.filter((ratio) => ratio < 1).length
  const over = ratios.filter((ratio) => ratio > 1.3).length
  console.log(
    `\n${ratios.length}/${cases.length} results checked. ` +
      `${faster} faster than GNU R, ${over} over 1.30×. ` +
      `Median ratio ${median.toFixed(2)}×, highest ${slowest.ratio.toFixed(2)}× for \`${slowest.expr}\`.`
  )
  console.log(
    `Counting each checked expression once, R.rs saved ${saved.toFixed(3)} ms ` +
      `on faster cases and spent ${extra.toFixed(3)} ms extra on slower cases.`
  )
}
