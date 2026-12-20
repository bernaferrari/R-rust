// Exercise the actual encoded response, including the Wasm MIME type required
// by instantiateStreaming. Bind only to loopback and serve the two build files.
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { createServer } from "node:http"
import { once } from "node:events"
import { chromium } from "@playwright/test"

const root = new URL("../../target/website-runtime-slim/", import.meta.url)
const glue = await readFile(new URL("r_wasm.js", root))
const packed = await readFile(new URL("r_wasm_bg.wasm.br", root))
assert.ok(packed.length < 10_000_000, `Slim Wasm exceeded 10 MB: ${packed.length} bytes`)

const server = createServer((req, res) => {
  switch (req.url) {
    case "/":
      res.writeHead(200, { "Content-Type": "text/html" }).end("<!doctype html>")
      break
    case "/r_wasm.js":
      res.writeHead(200, { "Content-Type": "text/javascript" }).end(glue)
      break
    case "/r_wasm_bg.wasm":
      res.writeHead(200, {
        "Content-Type": "application/wasm",
        "Content-Encoding": "br",
        "Content-Length": packed.length,
      }).end(packed)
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
      const resource = performance.getEntriesByType("resource").find(
        (entry) => entry.name.endsWith("/r_wasm_bg.wasm")
      )
      return { output, header: Array.from(png.slice(0, 8)), bytes: resource.encodedBodySize }
    } finally {
      session.free()
    }
  })
  assert.equal(result.output, "1 2")
  assert.deepEqual(result.header, [137, 80, 78, 71, 13, 10, 26, 10])
  assert.equal(result.bytes, packed.length)
  console.log(`Chromium fetched ${packed.length} bytes and ran lm() and plot().`)
} finally {
  await browser?.close()
  server.close()
}
