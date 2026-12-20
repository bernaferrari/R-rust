# R.rs · R in Rust. On your device.

[Watch the film](https://bernaferrari.github.io/R-rust/film/) · [Download the MP4](../website/public/film/R-rust.mp4) · [English captions](../website/public/film/R-rust.vtt)

[![R.rs. R in Rust. On your device.](../website/public/film/Cover.png)](https://bernaferrari.github.io/R-rust/film/)

R.rs runs in browsers through WebAssembly and natively on Android. The film follows 84 days of sample step counts from one screen to the other. The device illustrations show the same data at two sizes.

## Why embed R.rs?

The film compares R.rs against native GNU R and browser-based webR in their respective environments. Both comparisons used three warm runs on an Apple M2 Max. For each task, divide the median R.rs time by the reference median. The film shows how far the median of those ratios falls below 1, rounded to a whole percent.

| Comparison | Median time saved | Faster tasks | Measurements |
| --- | ---: | ---: | --- |
| Native vs GNU R 4.6.2 | **8%** | 51 of 83 | [Native CSV](../docs/native-benchmarks.csv) |
| Default Wasm vs webR 0.6.1 | **32%** | 56 of 57 | [Browser CSV](../docs/webr-benchmarks.csv) |

The default browser build is the speed-optimized build labeled “Slim” in the CSV. It had one win within 5% and one tie at the published precision. In the native suite, GNU R won 32 tasks. The film uses [the published builds and methods](../docs/benchmark-comparison.md). These comparisons measure runtime on a Mac. They do not measure Android speed, model inference or comparative security.

The [interpreter core](../crates/r-core/src/lib.rs) forbids unsafe Rust. [Ownership checks](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) prevent common memory errors in safe Rust. The [browser memory limit](../website/src/components/CompatibilityPage.tsx) applies to Wasm linear memory. Untrusted scripts still need isolation. See the [safety audit](../docs/safe-api-audit.md).

## One question

**“Am I walking more lately?”** A future on-device AI agent could choose R instead of JavaScript to analyze the data and draw a chart. In this sample, the daily average rose from 6,579 steps in weeks 5–8 to 7,957 in weeks 9–12, an increase of 21%. The agent is a concept. The calculations are real.

[Try the R.rs runtime in Rove](https://bernaferrari.github.io/R-rust/editor/?example=loess) · [Embed it in an app](../README.md#try-it-locally)

## Same Steps

A short piano theme opens the film. The guitar answers, then bass and brushes settle into a bossa nova rhythm as the browser and phone appear. The rhythm drops away at the memory grid. When the walking question appears, the opening melody returns and climbs with the graph. Its last chord rings out over the R.rs logo.

## Reproduce the film

The 42-second master is 1920 × 1080 at 30 fps with a stereo score and optional English subtitles. The [watch page](../website/public/film/index.html) includes the transcript. Playback starts on request.

From the repository root, install the website fonts and Python packages. FFmpeg needs the libx264 and AAC encoders.

```sh
(cd website && pnpm install --frozen-lockfile)
uv venv --python 3.12 promo/.venv
uv pip install --python promo/.venv/bin/python skia-python==144.1 numpy==2.5.5 fonttools==4.69.1 brotli==1.2.0
(cd promo && .venv/bin/python score.py && .venv/bin/python film.py)
```

The renderer writes the cover and video to [website/public/film](../website/public/film/). To preview individual frames, run `promo/.venv/bin/python promo/film.py 2 8 14 21 27 35 40`. The previews go in `target/promo/`.

## Verify the data

The [sample analysis](analysis.R) computes weekday and weekly means and compares the final two four-week periods before rounding. The renderer reads [the resulting values](analysis.txt) and animates the points, calendar and line chart. The [score](score.py) synthesizes the guitar, bass, percussion, room sound and keys locally. The published mix layers the Steinway instrument installed with GarageBand over those keys. The instrument library stays on the Mac. On machines without that bank the renderer uses the synthesized keys alone, preserving the melody and timing.

```sh
scripts/cargo_dev.sh build --release -p r-host-cli
target/release/r-host-cli --vanilla promo/analysis.R > target/film-runtime.txt
Rscript --vanilla promo/analysis.R > target/film-reference.txt
cmp target/film-runtime.txt target/film-reference.txt
sed 's/[[:blank:]]*$//' target/film-runtime.txt | cmp - promo/analysis.txt
```
