# Everyday analysis readiness

The goal is to run the scripts, data and packages people need for routine
analysis with behavior they can verify against GNU R. The versioned inventory
includes file and package workflows alongside statistical checks.
[Workflow inventory](../tests/everyday-analysis/workflows.json)

Version 2 adds a multinomial fit with nnet 7.3-21 to the original 20
workflows. Run it with `--workflow package-nnet`. GNU R installs the
pinned CRAN archive. Native Rport and Wasm load the same R sources
and use session-local Rust implementations of the seven registered
routines. The comparison includes convergence, deviance, three
class predictions and all 450 fitted probabilities to eight decimal
places. This covers a specific package version and analysis. Arbitrary
shared libraries remain unsupported.

Of 21 workflows, 19 must pass on each target to reach 90% and 20 to
reach 95%. Every declared workflow stays in the denominator. A pass requires a measured result, and an
unmeasured workflow earns no credit. Silent wrong results, crashes and data
loss in supported workflows block release even when the score is high.

At `981bfe89a`, **21 of 21 workflows passed** on both native Rport and
production Wasm. The ten fresh-session checks included loading R6,
KernSmooth, nnet, poorman and tinyplot from pinned sources. The two
tinyplot runs on each target produced single-page PDFs with both panels,
the expected labels and points. A separate rejection test confirmed that
an unsupported compiled package left the session and user file intact.
[Version 2 scorecard](ci-checkpoints/everyday-analysis-v2-981bfe89a.json)

[CI run 48929960924](https://github.com/bernaferrari/R-rust/actions/runs/48929960924)
passed all 1,285 exact conformance cases. The broader upstream suite
recorded 39 passes, 16 failures and 30 skips. The 100,000-row autoregression
passed natively and exceeded the 64 MiB browser session budget. The same
browser session recovered, and independent 10,000- and 25,000-row fits
matched GNU R.

At `0b0096bb`, all **20 workflows** passed on native ARM and production
Wasm against pinned GNU R. Restoring lazy `ifelse()` branch evaluation and
routing extrema warnings through R condition handlers restored the tinyplot
transcript. Both native and Wasm exported and verified both faceted PDFs.
The scorecard also checked workspace interchange, R6, the compiled KernSmooth
routine, the grouped poorman join, and the report rebuild.
[Workflow scorecard](ci-checkpoints/everyday-analysis-v1-0b0096bb.json)
[Release verification](ci-checkpoints/rove-release-verification-0b0096bb.json)

At `81f9c32c`, all **20 workflows** passed again on native Rport and
production Wasm. The build also passed 62 Chromium tests, 370 release
tests across the four affected crates, and Clippy. Each of the 85 upstream
cases had the same result as at `1ba0deb5`.
[Benchmark and verification receipt](ci-checkpoints/wasm-startup-and-scalar-loop-81f9c32c.json)

At `1ba0deb5`, all **20 workflows** passed on native Rport and production
Wasm. Chromium passed 62 browser tests and 13 production preview tests.
The workspace passed 591 tests with four ignored. Native ARM and ARM
Miri passed PNG rendering and pixel checks after raster serialization and
replay. The pinned upstream inventory recorded 16 passes, 39 failures,
and 30 skips.
[ARM performance and verification receipt](ci-checkpoints/arm-renderer-performance-1ba0deb5.json)

At `cf028ef8`, all **20 workflows** passed on native Rport and production
Wasm again. All 62 Chromium tests and 13 production preview tests passed.
The workspace passed 587 tests with four ignored. Both Android lifecycle
tests passed on arm64 API 36 and relaunch reached the foreground in a new
process. Native and Wasm produced the expected raster pixels before and
after serialized replay.

Upstream recorded the same 16 passes, 39 failures, and 30 declared skips.
Across both portable Wasm generations, 144 of 168 R contracts passed.
The same two auxiliary checks also failed.
[Scorecard](ci-checkpoints/everyday-analysis-v1-cf028ef8.json)
[Performance and verification receipt](ci-checkpoints/runtime-performance-cf028ef8.json)

At `fb3a4bb7`, all **20 workflows** passed again on native Rport and
production Wasm. This candidate includes the deparse recursion guard.
It also matches GNU R's complex printing contract. The full portable
Wasm suite ran all 168 contracts in each of two fresh generations.
Both generations passed 144 contracts and failed the same 24. The separate
default byte-diagnostic and browser filename-length checks also failed in
both generations.

The complete upstream inventory recorded 16 passes, 39 failures, and 30
declared skips. The complex arithmetic slice recovered. The whole
`complex.R`, `reg-IO.R`, and `structure.R` drivers progressed past the
repaired behavior and still show independent transcript differences.
[Scorecard](ci-checkpoints/everyday-analysis-v1-fb3a4bb7.json)
[Release verification](ci-checkpoints/rove-release-signoff-fb3a4bb7.json)
[Upstream triage](ci-checkpoints/upstream-triage-fb3a4bb7.md)

At `e028b4a1`, **20 of 20 workflows (100%)** passed on native Rport and
production Wasm against pinned GNU R. The original PDF, grid, and report
scripts passed their artifact checks. The PDF preserved the previous file
after a rejected raster export. The grid figures kept their expected labels
and geometry after serialized replay. The report rebuilt the same HTML
and CSV in fresh sessions after a measurement changed.

Three real packages ran twice per target. KernSmooth 2.23-27 evaluated a
kernel density through its compiled linear binning routine. poorman 0.2.7
joined prices and grouped the resulting revenue. tinyplot 0.8.1 exported
a PDF with both labeled panels and plotted points. The pinned R6 2.6.1,
multi-file project, and workspace interchange workflows also passed.

On the same candidate, all 62 Chromium tests passed. Native and Wasm
matched the expected raster pixels before and after replay in fresh
sessions. The workspace suite passed 586 tests with 4 ignored, and
workspace Clippy passed with warnings denied. Both Android lifecycle tests
passed on arm64 API 36. A separate force-stop and relaunch reached the
foreground in a new process.

The complete upstream inventory recorded 15 passes, 40 failures, and 30
declared skips. The portable Wasm runner passed the encoding contracts,
then stopped at complex-number formatting. These results keep broader
GNU R parity open.
[Scorecard](ci-checkpoints/everyday-analysis-v1-e028b4a1.json)
[Release verification](ci-checkpoints/rove-release-signoff-e028b4a1.json)

At `42fd3e09`, **14 of 20 workflows (70%)** passed on native Rport and
production Wasm. Multi-file projects, CSV export and reimport, workspace
interchange, and the pinned R6 analysis passed on both targets. Three
workflows failed on both targets. The PDF fixture was rejected because
`pdf()` did not accept `compress = FALSE`, grid recording could not resolve
`C_devcontrol`, and the repeatable report failed when `data.frame()` rejected
a length-one column. The compiled-package, wrangling-package, and
plotting-package workflows have no measured outcome.
[Scorecard](ci-checkpoints/everyday-analysis-v1-42fd3e09.json)
[Browser, upstream and Android results](ci-checkpoints/browser-follow-up-42fd3e09.json)

At `d55ab963`, **17 of 20 workflows (85%)** passed on native Rport and
production Wasm. The `grid` workflow rendered and inspected 14 PDFs on
each target. Page counts, labels and rectangle bounds matched pinned GNU
R. A half-inch rectangle measured 36 points on both page sizes, and
resizing preserved the text size. Three package workflows remain
unmeasured. [Scorecard](ci-checkpoints/everyday-analysis-v1-d55ab963.json)
[Grid receipt](ci-checkpoints/everyday-grid-d55ab963.json)

At `1790c295`, **16 of 20 workflows (80%)** passed on both targets. The
pinned R6 workflow also verified that loading refuses incompatible versions
for namespace imports and package attachment. A failed load left the
target namespace unregistered. A retry succeeded after making R6
available, and a loaded R6 kept its identity when the library path changed.
The test includes an unused Imports entry and a newer R requirement.
[Scorecard](ci-checkpoints/everyday-analysis-v1-1790c295.json)
[R6 receipt](ci-checkpoints/everyday-r6-1790c295.json)

At `0ea69c8a`, **16 of 20 workflows (80%)** passed on native Rport
and production Wasm. A source script rebuilt an HTML report, a CSV table and
a PDF with two fitted lines after one source measurement changed. Both
targets matched the HTML and CSV produced by pinned GNU R in each run.
Independent figure checks verified the eight observations, the fitted
lines and the labels. The second run started in a fresh session with the
previous artifacts present.
[Scorecard](ci-checkpoints/everyday-analysis-v1-0ea69c8a.json)
[Report receipt](ci-checkpoints/everyday-report-0ea69c8a.json)

At `3e5bbcbb`, **15 of 20 workflows (75%)** passed on both targets.
An ordinary `pdf()` script exported a labeled scatterplot with visible
data points, axes, a fitted line and a dashed reference line. Independent
Poppler checks compared the figure to pinned GNU R. A second export with
unsupported raster content reported an error and preserved the existing
file byte for byte on both targets.
[Scorecard](ci-checkpoints/everyday-analysis-v1-3e5bbcbb.json)
[Plot receipt](ci-checkpoints/everyday-base-plot-3e5bbcbb.json)

At `6b6dfaab`, **14 of 20 workflows (70%)** passed on native Rport and the
smaller production Wasm build. Fresh sessions repeated the CSV round
trip, nine workspace interchange combinations, and the pinned R6 analysis.
[Scorecard](ci-checkpoints/everyday-analysis-v1-6b6dfaab.json)
[Production Wasm receipt](ci-checkpoints/wasm-bundle-6b6dfaab.json)

At `87328a0c`, **14 of 20 workflows (70%)** passed on both native Rport and
production Wasm. An ordinary multi-file project now copies its nested source
tree, reads sibling CSV input through `source(chdir = TRUE)`, writes the
same grouped report as pinned GNU R, and restores the caller’s working
directory after both success and error. The workflow also verifies merge
conflicts, output cleanup and unchanged inputs.
[Scorecard](ci-checkpoints/everyday-analysis-v1-87328a0c.json)
[Production Wasm receipt](ci-checkpoints/wasm-bundle-87328a0c.json)

At `bc598c83`, the smaller production Wasm package and native Rport both
passed **13 of 20 workflows (65%)**. All 12 selected native GNU conformance
cases passed. The package repeated the CSV round trip, all nine workspace
interchange combinations, and the pinned R6 analysis.
[Scorecard](ci-checkpoints/everyday-analysis-v1-bc598c83.json)
[Production Wasm receipt](ci-checkpoints/wasm-bundle-bc598c83.json)

At `a0d25066`, **13 of 20 workflows (65%)** passed on both native Rport and
optimized Wasm. The pinned R6 2.6.1 package constructed an analysis object
and returned the same result on GNU R, native Rport, and Wasm. The browser
session loads explicitly supplied R sources from its private package library.
The check also covers unavailable packages, incomplete metadata, version
constraints, native compilation refusal, and session isolation.
[Scorecard](ci-checkpoints/everyday-analysis-v1-a0d25066.json)
[R6 receipt](ci-checkpoints/everyday-r6-a0d25066.json)

At `56a3fe41`, **12 of 20 workflows (60%)** passed on both native Rport and
optimized Wasm. The workspace workflow saved a fitted model and its source
data from GNU R, native Rport and production Wasm. Fresh sessions on all three
engines read every file and returned the same predictions. The module also
completed all 328 production contract executions and recovery checks.
[Scorecard](ci-checkpoints/everyday-analysis-v1-56a3fe41.json)
[Workspace interchange receipt](ci-checkpoints/everyday-workspace-56a3fe41.json)

At `169031b1`, **11 of 20 workflows (55%)** passed on native Rport and
optimized Wasm. The new checks cover seasonal forecasting, seeded resampling,
gzip tabular import, and reloading exported analysis data in a separate
session. The CSV exported by each target matched the GNU file byte for byte.
The optimized runtime completed all 328 contract executions and recovery
checks. [Scorecard](ci-checkpoints/everyday-analysis-v1-169031b1.json)
[Fresh-session file receipt](ci-checkpoints/everyday-file-round-trip-169031b1.json)

At `c7fa992f`, 7 of 20 workflows passed on both native Rport and optimized
Wasm, up from 2. The five additions cover missing data, categorical
summaries, local dates across daylight saving time, binomial probability
prediction and rank-deficient models. The optimized Wasm artifact passed all
322 public contract executions and all 77 Chromium tests on macOS arm64.
[Seven-workflow receipt](ci-checkpoints/everyday-analysis-v1-c7fa992f.json)

The first run passed 2 of 20 workflows on both native Rport and optimized
Wasm. It verified CSV import, joining, grouping and export, plus linear
model fitting, prediction and RDS persistence. The other 18 workflows had
no measured outcome in that run. The native shards ran at `89d670fe` and the Wasm
module used the same runtime sources with the new fixtures enabled.
[Baseline receipt](ci-checkpoints/everyday-analysis-v1-89d670fe.json)

Use a pinned strict GNU release report or the individual authenticated shards
that contain the workflow fixtures. For Wasm, use the output of the production
contract runner and the same module it executed. The scorecard verifies the
module checksum and requires both session generations to finish their recovery
checks. Save the scorecard with the source checkout and build receipts.
[How to run the gates](runtime-checkpoints.md)

```bash
python3 scripts/everyday_analysis_scorecard.py \
    --native-report "$report_dir/union.json" \
    --wasm-log "$report_dir/wasm-contracts.log" \
    --wasm-module "$report_dir/pkg/r_wasm_bg.wasm" > "$report_dir/everyday-analysis.json"
```

Repeat `--native-report` when using selected shards from the same source and
corpus. The JSON includes the inventory version, the native execution identity,
the Wasm digest and each workflow's outcome.

To verify a CSV export in a fresh session, run
`python3 scripts/everyday_analysis_sessions.py "$report_dir/pkg"`. It compares
the exported file and two independent sessions against pinned GNU R. Save its
JSON output and pass it as `--session-report` to the scorecard.

Set `--workflow fresh-session-restore` to run the nine GNU, native and Wasm
workspace combinations. Pass that JSON as a second `--session-report`.

Set `--workflow pure-r-package` to install the pinned R6 source on GNU R and
verify the same analysis through native Rport and the production Wasm package.
Pass its JSON as a third `--session-report`.

Set `--workflow base-plot-export` to check a real PDF against pinned GNU R
using `pdfinfo`, `pdftotext`, and `pdftoppm` from Poppler. Pass the JSON
output as another `--session-report`.

Set `--workflow repeatable-report` to build the HTML report, forecast
table, and PDF before and after changing the input CSV. The rendered figure
checks use the same Poppler tools. Pass the resulting JSON as another
`--session-report`.

Set `--workflow grid-layout` to compare the rendered PDFs from live,
serialized and fresh-session replay against pinned GNU R. The check
also verifies that a rejected replay preserves existing drawing.
Pass the resulting JSON as another `--session-report`.

## Project files in Wasm

R code resolves absolute paths inside its own virtual filesystem. Relative
paths use the session’s working directory. Host imports, exports and file
lists use validated keys relative to the session root. Directory copies,
metadata and connection writes stay inside the session. A quota refusal
during a copy leaves the previous destination intact. Browser paths do not
create links, and file modes are stored as virtual metadata. New native
files copied by `file.copy()` require a filesystem supporting hard links
for exclusive publication. Native directory copies reject destination
symlinks.

## PDF plots

The shipped native CLI and Wasm support file-backed base graphics through
`pdf()` and `dev.off()`. The device writes searchable vector PDF 1.4 in
RGB with bundled DejaVu Sans faces. It accepts literal filenames and
`onefile = TRUE`. Device width and height define the page, and `compress`
controls compression of the page drawing streams. The file is published
after a successful close. A failed export preserves an existing destination.

The device rejects raster images, unsupported glyphs, additional font
families, and alternate paper and color models. It accepts up to 256 pages,
subject to the session memory budget. Wasm PDF files also use the virtual
filesystem limits of 1 MiB per file and 8 MiB per session. PDF options for
title metadata and printer-specific layout settings are outside the verified
support boundary.

PDF replay recalculates recorded grid commands for the destination
page dimensions. When an incomplete or mixed recording requires a size
change, replay reports an error before changing the destination. Grid
character units still use a 12-point default when `pdf(pointsize = ...)`
specifies a different starting size.
