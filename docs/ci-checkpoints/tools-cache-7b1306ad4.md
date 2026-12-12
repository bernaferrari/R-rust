# Caching the tools database separately

Keep shipping the self-contained module. Separating the tools package saved
no raw bytes and added 7,892 Brotli bytes to a cold load in this experiment.
It did let Chromium recover a damaged tools cache by downloading 3,524,991
bytes instead of the entire 15,713,298-byte compressed module.

## Measurement

The input was the production module from commit `7b1306ad4`, SHA-256
`e9d2863e234423e34f277ead043f576da93b86475a20854491bd52c0fc92d760`.
It contained 8,339,134 bytes of code and 15,053,633 bytes of data.
The tools index, database, exports and S3 registrations occupied 3,553,158
contiguous bytes at offset 16,365,354. This build embeds the full database.
The older 2,071,297-byte estimate applies to a different package layout.

| Chromium 153.0.8010.12 on Apple silicon | Self-contained | Split |
| --- | ---: | ---: |
| Raw module bytes including all parts | 23,408,658 | 23,408,658 |
| Workbench bytes including runtime and metadata | 23,857,620 | 23,860,617 |
| Cold Brotli body bytes including JS | 15,717,973 | 15,725,865 |
| Cold session ready, ms | 318.1 | 331.4 |
| First tools call, ms | 23.1 | 23.3 |
| Offline runtime reload, ms | 142.0 | 160.7 |
| First tools call after reload, ms | 7.0 | 7.1 |

Timings are medians of three local HTTP trials per variant, alternating
order in fresh browser contexts. The first synchronous call checked the
exact output of `tools::file_ext("sample.csv")`. Warm runs reloaded the
test page, disabled networking, then initialized a new session from Cache
Storage. This tests runtime availability once the host page is available.
Both variants transferred zero bytes on warm runs. Timings include hashing,
cache writes on misses, compilation and session creation. Local timings
cannot predict the effect of network latency.

The Workbench estimate uses the existing production shell including its
source map, replacing the rust-runtime directory with the six runtime
package files (JS, Wasm, both declarations, package.json and optimization
receipt). The split estimate charges both parts, the manifest and the
prototype loader, leaving 2,353,783 bytes under 25 MiB. HTTP counts use
Brotli quality 9 and exclude headers, the common shell and injected test
harness. The split loader and metadata are accounted for in the raw budget.

## Reproduction

Install the website dependencies and Chromium, build the runtime and
Workbench, then run from the repository root.

```sh
node scripts/measure_tools_cache.cjs target/website-runtime apps/workbench/webApp/build/dist/wasmJs/productionExecutable
```

The experiment serves only in-memory assets on loopback. SHA-256 digests
from the local build version each cache key. Both paths verify every
download and cache hit. The split path also verifies the reassembled
module before instantiation. Each trial deliberately damages one cache
entry, checks that offline startup fails, and verifies the exact bytes
fetched on recovery. The production loader and package remain unchanged.
