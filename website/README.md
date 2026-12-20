# Rove website

Rove is a React app built with Vite. It runs [R.rs](../README.md) in a WebAssembly worker. The 18 gallery examples and their previews use the same runtime as the playground.

Examples run automatically after a 650 ms typing pause. Choose **Run manually** to make edits without executing them; **Run code** (or Cmd/Ctrl+Enter) then runs the current code. Stop terminates the worker and stays stopped until another edit or explicit run. Theme follows the system on first visit and remembers an explicit light/dark choice.

## Local setup

From this directory:

```bash
pnpm install --frozen-lockfile
pnpm build:runtime
pnpm dev
```

Run `pnpm build:runtime` again after changing Rust code. It builds the web package in `target/website-runtime` and prepares the worker assets. The dev server and production build select that package unless you set `RPORT_WASM_PKG`.

The website builds with `compact-packages`. R reads one compressed block
at a time from the bundled package databases. The first build spends extra
time packing the data. The browser needs no separate package downloads.

To use a prebuilt package, set `RPORT_WASM_PKG` to the output directory from `wasm-pack --target web`. Include the JavaScript, Wasm binary, and both TypeScript declaration files. Preparation rejects Node bindings and binaries without the 256 MiB memory ceiling before copying files.

## Local AI

Drafting is optional. Run Ollama on your computer with a local model installed.
Open **Local AI**, choose **Connect**, then select a model. If the browser blocks
the connection, allow this site’s exact origin with `OLLAMA_ORIGINS`. The
default endpoint is `http://localhost:11434`. You can also use `127.0.0.1`
or `[::1]` with HTTP or HTTPS.

**Connect** reads the model list. **Draft code** checks that list again before
sending the drafting instructions and up to 12,000 characters of your prompt
to the selected local endpoint. The browser omits credentials and refuses
redirects. Rove excludes models with Ollama cloud tags or remote metadata.
Use a local service you trust, since the browser cannot verify how a service
handles requests behind a local address. Review and edit the returned R code
before choosing **Run in playground**.

## Browser distribution

Run `pnpm build:runtime` from a clean checkout of the release commit, then
`pnpm pack:runtime` to package that build. The second command checks the
optimized binary against its SHA-256 receipt and writes an installable
`r-wasm-<version>.tgz` under `target/release-artifacts`. It uses npm locally
and does not publish. See the [worker example](../crates/r-wasm/README.md).

<a id="smaller-analysis-build"></a>

### R.rs

Use the default build for data analysis and visualization. It keeps the help topic index, modeling, graphics and PNG and PDF export. This is the speed-optimized profile called **Slim** in earlier benchmarks. The website and npm package use this build by default. Android uses the native runtime and is unaffected.

With Playwright Chromium installed, run `pnpm test:runtime` to check the default build. Chromium loads the Brotli response, fits a model, draws a plot and checks that the compressed Wasm and uncompressed JavaScript loader together stay below 9,000,000 bytes. Node checks the profile, file helpers and graphics exports.

The `target/website-runtime` directory contains the JS bindings, raw Wasm and `r_wasm_bg.wasm.br`. For browsers that accept Brotli, serve the `.br` bytes at the **original** `r_wasm_bg.wasm` URL with `Content-Type: application/wasm`, `Content-Encoding: br` and `Vary: Accept-Encoding`. Keep the raw file for other clients.

### R.rs Extended

Choose Extended for offline access to the complete base R reference manual or the [six package maintenance functions](../docs/runtime-checkpoints.md#browser-analysis-tools). These include entry points for building, checking and installing packages. Host tools and native CRAN binaries still have browser limitations. Extended is an optimized release build, previously called **Full**.

Run these commands from `website/` to build, test and package it separately.

```sh
pnpm build:runtime:extended
pnpm test:runtime:extended
pnpm pack:runtime:extended
```

The output goes to `target/website-runtime-extended` and `target/release-artifacts/r-wasm-extended-<version>.tgz`. Building or packing Extended leaves the default website assets and package intact. To preview it, run `RPORT_WASM_PKG=../target/website-runtime-extended pnpm dev`. Start `pnpm dev` without that override to use the default build again.

## Browser benchmarks

[Compare R.rs with webR in Chromium](../docs/performance.md#rrs-and-webr-in-chromium).
After setup, run `pnpm bench:webr` for the five core timings. Add `--models`
for [six linear fits](../docs/performance.md#linear-models), `--extended` for
more numerical routines, `--workloads` for [37 everyday operations](../docs/performance.md#everyday-workloads),
`--data` for [15 more data analysis cases](../docs/performance.md#data-analysis),
`--vectors` for [11 vector and matrix operations](../docs/performance.md#vector-and-matrix-operations),
or `--sizes` for Brotli sizes. Run `pnpm build:runtime:extended` and add `--compare-extended` to include R.rs Extended alongside the default build and webR.

The [native comparison](../docs/performance.md#native-gnu-r-and-openblas)
uses the same expressions. Build the release CLI first, then run
`pnpm bench:native --extended --models --workloads --data --vectors` with GNU R installed.

## Checks and production build

```bash
pnpm typecheck
pnpm lint
pnpm build
pnpm test:unit
pnpm exec playwright install chromium
pnpm test:e2e
RPORT_TEST_DIST=1 pnpm test:e2e --workers=1
```

`pnpm build` prepares the runtime, builds the client, creates an SSR bundle, and prerenders all eight pages so the same `App` markup is available before hydration. The code editor uses a stable server fallback before loading its interactive client bundle.

The final command serves the built `dist/` on port 4173 and exercises the console, editor, gallery, and mobile layouts in Chromium.

The gallery preview generator needs a running Vite server and Playwright:

```bash
SERVER_URL=http://127.0.0.1:5173 \
NODE_PATH=/absolute/path/to/playwright/node_modules \
node scripts/generate-previews.cjs
```

The generator runs every example in a fresh browser R worker, checks that plots contain PNG bytes or console examples contain output, and writes plot previews to `public/examples/`.

Prerequisites for `build:runtime`: Rust nightly-2026-08-25 with `rust-src` and
`wasm32-unknown-unknown`, plus `wasm-pack` on PATH. The runtime propagates R errors through Rust results and uses the stock Wasm standard library.

The website uses CPU Vello rendering in an isolated worker. The separate optional
GPU package exposes direct canvas and native window presentation; see
[`r-device-vello-gpu`](../crates/r-device-vello-gpu/README.md).

Production output is `dist/`. Serve it over HTTPS with `application/wasm` for Wasm
files and gzip or Brotli enabled. The static site has no hosted drafting route
and requires no API key. CI mocks Ollama’s HTTP responses.

## Focused pages and search metadata

The footer links to `/console/`, `/editor/`, `/examples/`, `/android/`, `/local-ai/`, `/embedding/`, and
`/compatibility/`. Each is rendered to its own HTML file with a unique title,
description, heading and Open Graph metadata. The editor is the same worker-backed
playground without the marketing sections. Gallery cards open the selected recipe
in that editor. No account or shared-script service is involved.

The Android tour uses the [native screenshots](../docs/screenshots) and opens
[the workbench example](../apps/workbench/examples/fuel-economy.R) in the
editor. **Save script** downloads the current editor text as a UTF-8 `.R` file.
In Rove, use **Files → Open file** to open it and run the script.
The transfer is manual. Session objects stay in their original runtime.
Keep the app revision in [Android.tsx](src/components/Android.tsx) aligned
with a tested source build when updating the tour.

Set the full public URL when building for deployment.

```bash
SITE_URL=https://your-domain.example/ pnpm build
```

Replace the example with the actual website URL. A subdirectory is supported:
`SITE_URL=https://your-domain.example/rove/ pnpm build` sets asset and page paths
accordingly. The build generates canonical URLs, Open Graph image/URL metadata,
`sitemap.xml`, and `robots.txt` from that address. When `SITE_URL` is unset, the
build uses `https://rove.example/`, a reserved preview address. Set `SITE_URL`
to the real public address before publishing so search engines and link
previews point to the deployed pages.

The homepage and film share a 1200 × 630 [link preview](public/r-rust-social.png).
Edit [the SVG](artwork/r-rust.svg) and run `pnpm render:social` with Playwright
Chromium and FFmpeg installed. Commit the PNG alongside the SVG. The Android page keeps
its tablet screenshot.

Serve `dist/` with directory index support (`/editor/` → `/editor/index.html`).
Use `404.html` as the host's custom **404 response**, rather than rewriting every
unknown URL to the homepage with status 200. If hosted below a subdirectory,
include the sitemap location in the domain's root robots.txt as appropriate.
The additional pages are useful destinations, not a promise of search ranking.

## Runtime resource contract

The shipped worker uses a **64 MiB R arena budget**, a **500,000-node budget**,
a **1 MiB result export admission budget**, and a **256 MiB hard maximum on Wasm
linear memory**. Captured stdout/stderr share a 1 MiB cap. The result admission
budget conservatively counts values, repeated references, strings and metadata
before formatting or host copying; it is not a promise to export every object
whose eventual text fits in 1 MiB. Excessive nesting is rejected as well.

Ordinary budget errors are reported without replacing the value with a successful
NULL. A fatal Wasm trap closes and resets the worker. The next request creates a
fresh session. Browser/JavaScript overhead, GPU resources and local AI weights
are outside the Wasm memory ceiling. Native embedding defaults remain unlimited;
hosts can set arena and result limits and use OS process controls when they need
a process-wide memory boundary.

`prepare-runtime.mjs` validates the memory declaration in both newly supplied and
already prepared Wasm artifacts, so an older unlimited package cannot silently
replace the bounded runtime. Rebuild old packages with `pnpm build:runtime`.

### Interactive R console

`/console/` is a chat-style REPL using Shadcn Message, Bubble, and Message Scroller. One isolated Wasm worker keeps variables between commands until navigation, reset, or a fatal runtime error. Enter runs; Shift+Enter inserts a line. Text and plots are returned automatically from a single evaluation. Reuse a command or download its plot. Each plot command opens a fresh device; put plot overlays in the same command. Stop resets the worker and its variables. The latest 500 commands are retained in browser memory and displayed with TanStack Virtual, with plot URLs released when discarded. Three starter conversations run real commands and leave a suggested follow-up with their variables available.

### Portable statistics checks

The browser dispatches `fft`, `mvfft`, and the statistical random generators to
the same portable Rust handlers used by native sessions. The former Wasm-only
unavailable stubs have been removed. `tests/wasm-stats.spec.ts` executes the real
worker against 29 pinned-GNU-R numerical fixtures, including forward/inverse FFT,
array and column transforms, 17 distribution samplers, parameter recycling and
RNG stream continuation. The tolerance accounts for R's printed numeric precision;
this is numerical fixture coverage, not universal floating-point parity.

Regenerate the fixture using the pinned oracle (the script checks its revision):

```sh
python3 website/scripts/generate-stats-oracle.py /path/to/pinned/bin/Rscript
```
