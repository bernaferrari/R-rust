import { execFileSync } from "node:child_process"
import { writeFile } from "node:fs/promises"
import { chromium } from "@playwright/test"

const source = new URL("../artwork/r-rust.svg", import.meta.url)
const destination = new URL("../public/r-rust-social.png", import.meta.url)
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } })
  await page.goto(source.href)
  const loaded = await page.evaluate(async () => {
    const faces = [...(await document.fonts.ready)]
    return faces.length === 2 && faces.every(face => face.status === "loaded")
  })
  if (!loaded) throw new Error("Install the website dependencies to render both Instrument Serif faces")
  // A palette keeps the linework sharp and the social preview under 300 KB.
  const png = execFileSync("ffmpeg", [
    "-v", "error", "-i", "pipe:0",
    "-filter_complex", "split[a][b];[a]palettegen=reserve_transparent=0[p];[b][p]paletteuse=dither=none",
    "-compression_level", "9", "-c:v", "png", "-f", "image2pipe", "pipe:1",
  ], { input: await page.screenshot() })
  await writeFile(destination, png)
} finally {
  await browser.close()
}
