import { test, expect } from "@playwright/test"
import { readFileSync } from "node:fs"

test("original package and compiled method contracts survive a public runtime reset", async ({
  page,
}) => {
  const names = [
    "namespace-s3-startup-contract",
    "base-print-methods-public-contract",
    "compiled-dots-public-contract",
    "vector-print-limits-public-contract",
    "print-digits-public-contract",
    "prmatrix-public-contract",
    "condition-handler-stack-public-contract",
    "attribute-print-public-contract",
  ]
  const contracts = names.map((name) => ({
    name,
    source: readFileSync(
      new URL(
        `../../crates/r-runtime/tests/fixtures/${name}.R`,
        import.meta.url
      ),
      "utf8"
    ),
    expected: readFileSync(
      new URL(
        `../../crates/r-runtime/tests/fixtures/${name}.out`,
        import.meta.url
      ),
      "utf8"
    ),
  }))
  await page.goto("/console/")
  const output = await page.evaluate(async (contracts) => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    const values = []
    try {
      for (let generation = 0; generation < 2; generation++) {
        if (generation) runtime.reset()
        for (const source of [
          "!exists('reset_fixture_marker', envir=.GlobalEnv, inherits=FALSE)",
          ...contracts.map(({ source }) => source),
          "reset_fixture_marker <- 42L; identical(reset_fixture_marker,42L)",
        ]) {
          const result = await runtime.run(source, "console")
          values.push({ output: result.output, error: result.error ?? null })
        }
      }
      return values
    } finally {
      runtime.dispose()
    }
  }, contracts)
  expect(output).toEqual(
    [0, 1].flatMap(() =>
      [
        "[1] TRUE\n",
        ...contracts.map(({ expected }) => expected),
        "[1] TRUE\n",
      ].map((output) => ({ output, error: null }))
    )
  )
})

test("console preserves explicit bytes across errors and nested capture", async ({
  page,
}) => {
  await page.goto("/console/")
  const results = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      const values = []
      for (const source of [
        "cat('first'); 1+1; cat(' \\n\\nsecond\\t'); invisible(42)",
        "cat('partial  '); stop('broken')",
        "z <- capture.output({cat('line 1\\n'); y <- capture.output(cat('line 2')); cat('line 3')}); dput(y); dput(z); cat('recovered')",
        "cat('ok'); 42",
      ]) {
        const { output, error } = await runtime.run(source, "interactive")
        values.push({ output, error: error ?? null })
      }
      return values
    } finally {
      runtime.dispose()
    }
  })
  expect(results).toEqual([
    { output: "first[1] 2\n \n\nsecond\t", error: null },
    { output: "partial  ", error: expect.stringContaining("broken") },
    { output: '"line 2"\nc("line 1", "line 3")\nrecovered', error: null },
    { output: "ok[1] 42\n", error: null },
  ])
})
