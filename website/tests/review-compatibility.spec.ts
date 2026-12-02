import { readFileSync } from "node:fs"
import { expect, test } from "@playwright/test"

const contracts = ["1220_review_statistics", "1221_review_language"].map(
  (name) => ({
    name,
    code: readFileSync(
      new URL(`../../tests/conformance/cases/${name}.R`, import.meta.url),
      "utf8"
    ),
    expected: readFileSync(
      new URL(`../../tests/conformance/golden/${name}.out`, import.meta.url),
      "utf8"
    ),
  })
)

for (const { name, code, expected } of contracts) {
  test(`browser worker matches GNU R for ${name}`, async ({ page }) => {
    await page.goto("/console/")
    const result = await page.evaluate(async (source) => {
      const { RRuntime } = await import("/src/runtime/r-runtime.ts")
      const runtime = new RRuntime()
      try {
        return await runtime.run(source, "console")
      } finally {
        runtime.dispose()
      }
    }, code)
    expect(result.error).toBeUndefined()
    expect(result.output).toBe(expected)
  })
}
