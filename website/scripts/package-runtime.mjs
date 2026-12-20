import { execFileSync } from "node:child_process"
import { createHash } from "node:crypto"
import {
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { checkBrowserPackage } from "./browser-package.mjs"
import { runtimeProfile } from "./runtime-profile.mjs"

const root = fileURLToPath(new URL("../../", import.meta.url))
const {
  name,
  packageName,
  extended,
  output: source,
} = runtimeProfile(process.argv.slice(2))
const build = extended ? "build:runtime:extended" : "build:runtime"
const output = join(root, "target/release-artifacts")
const receipt = "rust-runtime-optimization.json"
const files = [
  "r_wasm.js",
  "r_wasm.d.ts",
  "r_wasm_bg.wasm",
  "r_wasm_bg.wasm.d.ts",
  receipt,
]
const notices = [
  "LICENSE",
  "COPYING",
  "NOTICE.md",
  "docs/license-provenance.md",
  "docs/upstream-port-map.tsv",
]
await mkdir(output, { recursive: true })
const stage = await mkdtemp(join(output, "browser-"))
try {
  await mkdir(join(stage, "docs"))
  for (const file of files)
    await copyFile(join(source, file), join(stage, file))
  for (const file of notices)
    await copyFile(join(root, file), join(stage, file))
  await copyFile(
    join(root, "crates/r-graphics-engine/assets/DejaVu-LICENSE.txt"),
    join(stage, "docs/DejaVu-LICENSE.txt")
  )
  await copyFile(
    join(root, "crates/r-wasm/README.md"),
    join(stage, "README.md")
  )
  await checkBrowserPackage(stage)
  const { output: expected } = JSON.parse(
    await readFile(join(stage, receipt), "utf8")
  )
  const binary = await readFile(join(stage, "r_wasm_bg.wasm"))
  if (createHash("sha256").update(binary).digest("hex") !== expected.sha256)
    throw new Error(
      `Wasm does not match the optimization receipt. Run pnpm ${build}.`
    )
  const metadata = JSON.parse(
    await readFile(join(source, "package.json"), "utf8")
  )
  if (metadata.rRsProfile !== name || metadata.name !== packageName)
    throw new Error(`Expected ${name}. Run pnpm ${build} before packing.`)
  metadata.files = [...files, ...notices, "docs/DejaVu-LICENSE.txt"]
  await writeFile(
    join(stage, "package.json"),
    JSON.stringify(metadata, null, 2) + "\n"
  )
  execFileSync(
    "npm",
    ["pack", "--ignore-scripts", "--pack-destination", output],
    {
      cwd: stage,
      stdio: "inherit",
    }
  )
} finally {
  await rm(stage, { recursive: true, force: true })
}
