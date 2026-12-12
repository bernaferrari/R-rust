# Rove · A playground for R

[Watch the 24-second promo](Rove.mp4) · 1920 × 1080 · 30 fps · stereo

The film introduces Rove as a playground for R. Dots framing the wordmark
become a scatterplot as the R code appears. The orange LOESS
curve resolves into a capture of the browser editor. Two animated studies
follow, showing simulated growth and correlations. The closing link points
to the project repository.

## Render

Run from this directory with Python 3.12 and FFmpeg with libx264.
The script reads Instrument Serif and Inter from the website dependencies.
Set FONTS to another website/node_modules directory if needed.

```sh
(cd ../website && pnpm install --frozen-lockfile)
uv venv --python 3.12
uv pip install skia-python==144.1 numpy==2.5.5 fonttools==4.69.1 brotli==1.2.0
.venv/bin/python score.py
.venv/bin/python film.py
```

For a quick preview, run `.venv/bin/python film.py 5 12 22` to write
640 × 360 frames to /tmp/f5.png, /tmp/f12.png and /tmp/f22.png.

## Source material

- `editor.png` captures the local website build at /editor/?example=loess
  in Chrome at 1280 × 770 with device scale factor 2.
- `signal.txt` contains the Rove console output of `cat(y, predict(fit))`
  after the example’s seed 42 data generation and model fit.
- `walks.txt` contains the 70 paths from the “Explore possible futures”
  example. In Rove, run the following to regenerate the rows.

  ```r
  set.seed(19)
  for (i in 1:70) cat(0, cumsum(rnorm(80, mean = 0.35, sd = 1.8)), "\n")
  ```

- The matrix uses the rounded coefficients in the website’s
  `woven-rosette.png` example. The film redraws the plots for motion.
- `score.py` synthesizes the original instrumental and percussion at
  48 kHz. No samples or third-party music are required.
