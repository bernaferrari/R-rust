# R in Blood

[Render the 42-second film locally](#render-the-film) · [English captions](R-in-Blood.vtt) · [Raw measurements](results.json)

![R in Blood, an R interpreter written in Blood](Cover.png)

How much CPU time does it take to start R and fit a line? The film runs the same R code with the [Blood interpreter](../../blood/README.md) and GNU R. It uses all 32 cars in `mtcars`. Both programs printed the same intercept and slope to four decimal places, `37.2851` and `-5.3445`. In this model, an extra 1,000 pounds corresponds to about 5.34 fewer miles per gallon.

## Median CPU time per process

| Workload | R in Blood | GNU R 4.6.2 |
| --- | ---: | ---: |
| Start and run `cat(1)` | 22.0 ms | 177.2 ms |
| Fit `lm(mpg ~ wt, mtcars)` once | 24.1 ms | 195.0 ms |
| Fit the same model 1,000 times | 182.6 ms | 425.5 ms |

Each dot represents one fresh process on an Apple M2 Max running macOS 27.3. For each workload, [the harness](measure.py) alternated the order of the two programs, discarded two warmup pairs and kept 11 pairs. The bars include startup, evaluation, printing and exit. The model scripts print the final coefficients once. The harness checks stdout byte for byte and requires an empty stderr and a successful exit.

The metric adds user and system CPU time from child processes. Other builds were running on this machine. The [record](results.json) includes wall times so you can see the variation. The 57% reduction compares only the 1,000-fit process medians, calculated as `100 × (1 − 182.590 / 425.451)` and rounded. The two CLIs initialize different environments. The first row gives a baseline for that cost. These measurements do not establish how fast other models, long-lived sessions or packages run.

The film uses the [published validation snapshot](https://github.com/bernaferrari/R-rust/blob/5d2f7dab3f8ff1c1aa98d8cacb21e8b5c317e9e5/blood/migration/README.md#current-validation) for the final grid. Of 1,309 shared cases, 1,211 matched byte for byte and 96 matched after whitespace normalization. Two differed. The interpreter implements part of R.

## Reproduce the measurements

The film used the Blood source at commit `5d2f7dab3` with Blood 0.0.25 and the release build. From the repository root on macOS with the pinned Blood toolchain and GNU R 4.6.2 available, run the following commands. The new measurements go under `target/` so the original record stays intact.

```sh
mkdir -p target/blood-film
(cd blood && blood build --release -o ../target/blood-film/rblood)
python3 promo/blood/measure.py target/blood-film/rblood "$(command -v Rscript)" target/blood-film/results.json
```

## Render the film

The full render writes `promo/blood/R-in-Blood.mp4`. Git ignores this local output.

The renderer reads the checked-in measurements and uses the [project's film dependencies](../README.md#reproduce-the-film), Menlo on macOS and FFmpeg with libx264 and AAC. The animated knot is a projected 3D surface. [Pulse](pulse.py) synthesizes the original stereo score locally. The MP4 includes optional English subtitles.

```sh
(cd website && pnpm install --frozen-lockfile)
uv venv --python 3.12 promo/.venv
uv pip install --python promo/.venv/bin/python skia-python==144.1 numpy==2.5.5 fonttools==4.69.1 brotli==1.2.0
promo/.venv/bin/python promo/blood/film.py 2 9 16 22 28 36 40
promo/.venv/bin/python promo/blood/film.py
```

The first invocation writes preview frames under `target/blood-film/`. The second writes the cover, captions and 1920 × 1080, 30 fps master here.
