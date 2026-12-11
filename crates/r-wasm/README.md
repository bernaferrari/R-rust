# Rove for the browser

This experimental Rust port of GNU R runs locally in WebAssembly. It supports a subset of R and its standard packages. Verify calculations against GNU R before relying on them.

Install the local tarball with `npm install ./r-wasm-0.1.0.tgz`. In a module worker built with Vite, run

```js
import init, { WasmRSession } from "r-wasm"

async function run() {
  await init()
  const session = new WasmRSession()
  try {
    session.eval_checked("x <- c(2, 4, 6)")
    postMessage(session.eval_checked("mean(x)")) // "[1] 4\n"
  } finally {
    session.close()
    session.free()
  }
}

run().catch(error => postMessage(error.message))
```

Keep the session open across commands to retain variables. Catch errors from
`eval_checked` and show the message to the user. Run code in a dedicated worker
so the UI can terminate long computations. Terminating the worker discards the
session and its virtual files. Serve the Wasm file as `application/wasm`.

The module has a 256 MiB linear memory ceiling. Sessions have a 64 MiB tracked
allocation budget and a 500,000 node limit. See [the project](https://github.com/bernaferrari/R-rust)
for source, compatibility notes, and the complete worker example.
