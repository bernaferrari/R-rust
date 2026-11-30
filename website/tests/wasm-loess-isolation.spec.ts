import { test, expect } from "@playwright/test"
import { readFileSync } from "node:fs"

const contract = readFileSync(
  new URL(
    "../../crates/r-runtime/tests/fixtures/loess-isolation.R",
    import.meta.url
  ),
  "utf8"
)

test("LOESS models survive later fits and serialization in a browser worker", async ({
  page,
}) => {
  await page.goto("/console/")
  const output = await page.evaluate(async (code) => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      return (await runtime.run(code, "console")).output.trim()
    } finally {
      runtime.dispose()
    }
  }, contract)
  expect(output).toBe("[1] TRUE")
})
