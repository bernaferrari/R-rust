// Exercise the actual encoded response, including the Wasm MIME type required
// by instantiateStreaming. Bind only to loopback and serve the two build files.
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { createServer } from "node:http"
import { once } from "node:events"
import { chromium } from "@playwright/test"

const root = new URL("../../target/website-runtime/", import.meta.url)
const glue = await readFile(new URL("r_wasm.js", root))
const packed = await readFile(new URL("r_wasm_bg.wasm.br", root))
// Count the loader at its full size even when a CDN might compress it.
const budget = 9_000_000
const total = glue.length + packed.length
assert.ok(
  total < budget,
  `R.rs Wasm and JS must stay below 9 MB, got ${total} bytes`
)

const server = createServer((req, res) => {
  switch (req.url) {
    case "/":
      res.writeHead(200, { "Content-Type": "text/html" }).end("<!doctype html>")
      break
    case "/r_wasm.js":
      res.writeHead(200, { "Content-Type": "text/javascript" }).end(glue)
      break
    case "/r_wasm_bg.wasm":
      res
        .writeHead(200, {
          "Content-Type": "application/wasm",
          "Content-Encoding": "br",
          "Content-Length": packed.length,
        })
        .end(packed)
      break
    default:
      res.writeHead(404).end()
  }
})
server.listen(0, "127.0.0.1")
await once(server, "listening")
let browser
try {
  browser = await chromium.launch()
  const page = await browser.newPage()
  await page.goto(`http://127.0.0.1:${server.address().port}/`)
  const result = await page.evaluate(async () => {
    const { default: init, WasmRSession } = await import("/r_wasm.js")
    await init()
    const session = new WasmRSession()
    try {
      session.eval_checked("x <- 1:5; y <- 2 * x + 1")
      const output = session.eval_checked("cat(round(coef(lm(y ~ x))))")
      const png = session.render_png("plot(x, y)", 600, 440)
      const resources = performance
        .getEntriesByType("resource")
        .filter((entry) => new URL(entry.name).pathname !== "/favicon.ico")
        .map((entry) => [new URL(entry.name).pathname, entry.encodedBodySize])
      return { output, header: Array.from(png.slice(0, 8)), resources }
    } finally {
      session.free()
    }
  })
  assert.equal(result.output, "1 2")
  assert.deepEqual(result.header, [137, 80, 78, 71, 13, 10, 26, 10])
  assert.deepEqual(result.resources, [
    ["/r_wasm.js", glue.length],
    ["/r_wasm_bg.wasm", packed.length],
  ])
  console.log(
    `Chromium fetched ${total} bytes (${packed.length} Wasm + ${glue.length} JS) and ran lm() and plot().`
  )
} finally {
  await browser?.close()
  server.close()
}
