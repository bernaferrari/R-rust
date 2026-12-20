# R.rs, GNU R and webR on 57 shared tasks

[Back to the overview](../README.md#benchmarks) · [Native measurements](native-benchmarks.csv) · [Browser measurements](webr-benchmarks.csv) · [Reproduce the tests](performance.md)

Each number is the median time in **milliseconds per call** across three runs on an Apple M2 Max. **Bold** marks the lower time in each pair. Equal published times share the highlight.

| Environment | R.rs faster | Equal | Other engine faster |
| --- | ---: | ---: | ---: |
| Native vs GNU R | 30 | 0 | 27 |
| Browser vs webR | 55 | 2 | 0 |

Of the 55 browser wins, 54 exceeded 5%. The [native suite](performance.md#native-gnu-r-and-openblas) includes another 26 tasks, bringing the full count to 51 wins in 83.

## How to read the numbers

- **Native** compares R.rs at `5816ae07a` with GNU R 4.6.2 using single-threaded OpenBLAS. Each run measured seven batches after three warmups.
- **Browser** compares full R.rs at `755891734` with webR 0.6.1 in Chromium. Each run measured nine batches after three warmups. Both engines ran in workers.
- The two suites used the same [inputs and tasks](../website/scripts/benchmark-cases.mjs) in separate sessions. Browser times include parsing, checksums and a worker round trip. Native times exclude those costs. Compare the two native columns with each other and the two browser columns with each other.
- Both suites checked the results before reporting timings. Startup, installation and downloads are excluded. Small differences can change with machine load and timer resolution.

## Data and text

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Read a 1,000-row CSV | 0.2520 | **0.2450** | **1.10** | 1.40 |
| Filter a table by key | **0.0230** | 0.0248 | **0.13** | 0.22 |
| Join 1,000 rows to a lookup table | **0.0548** | 0.4712 | **1.40** | 2.00 |
| Find distinct values | **0.4472** | 0.8407 | **1.10** | 2.90 |
| Sort 100,000 numbers | **1.3828** | 2.1103 | **2.43** | 3.53 |
| Get the sorting order | **1.1223** | 1.7043 | **2.07** | 2.47 |
| Match 10,000 values to their positions | **0.0476** | 0.1514 | **0.25** | 0.50 |
| Flag duplicate values | **0.0433** | 0.0814 | **0.20** | 0.30 |
| Search text with a regular expression | **0.0615** | 0.1192 | **0.20** | 0.30 |
| Replace digits and measure string lengths | **0.0934** | 0.3265 | **0.30** | 0.65 |
| Count fields in delimited strings | **0.0100** | 0.1293 | **0.20** | 0.35 |
| Encode strings as categories | **0.2169** | 0.3986 | **0.55** | 0.65 |

## Summaries and groups

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Sum 100,000 numbers | **0.0931** | 0.1546 | **0.24** | 1.57 |
| Compute the mean | **0.1861** | 0.1864 | **0.27** | 4.30 |
| Compute the standard deviation | 0.3474 | **0.3450** | **1.22** | 10.11 |
| Find the median of 10,000 values | **0.0521** | 0.0834 | **0.22** | 0.32 |
| Calculate quartiles | **1.7445** | 1.9226 | **2.27** | 2.50 |
| Correlate 16 columns | **0.1773** | 0.1999 | **2.43** | 10.30 |
| Compute a running total | 0.1048 | **0.0986** | **0.28** | 2.05 |
| Count observations in each group | **0.0199** | 0.0250 | **0.23** | **0.23** |
| Average values by group | 0.0832 | **0.0672** | **0.55** | 0.65 |
| Sum values by group | 0.0264 | **0.0239** | **0.20** | 0.27 |
| Average a table column by group | 0.4755 | **0.4003** | **2.10** | 2.40 |
| Apply a mean function to each column | 0.1438 | **0.1397** | **1.25** | 1.50 |
| Calculate column means directly | **0.0096** | 0.0162 | **0.15** | 0.35 |
| Calculate row sums | 0.0098 | **0.0081** | **0.15** | 0.40 |

## Models and predictions

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Fit a line to 1,000 points | 0.2503 | **0.2066** | **0.86** | 1.20 |
| Fit a line from a prepared matrix | **0.0347** | 0.0363 | **0.18** | 0.22 |
| Fit a line using a data frame | 0.2171 | **0.1957** | **0.66** | 1.08 |
| Fit a model with three predictors | **0.2599** | 0.2705 | **0.70** | 1.34 |
| Combine group and numeric predictors | 0.3495 | **0.3366** | **1.13** | 1.73 |
| Fit a model with a log predictor | 0.2638 | **0.2133** | **0.68** | 1.10 |
| Fit a weighted line | 0.2816 | **0.2504** | **0.82** | 1.18 |
| Fit a line to a subset | 0.2322 | **0.2033** | **0.90** | 1.25 |
| Fit a logistic regression | 1.4045 | **1.2758** | **3.50** | 3.90 |
| Predict 1,000 new values | **0.0899** | 0.1086 | **0.70** | **0.70** |
| Smooth a curve through 1,000 points | **1.6320** | 2.6040 | **6.10** | 8.10 |

## Matrix calculations

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Multiply two 192 × 192 matrices | 0.3940 | **0.3529** | **1.43** | 2.75 |
| Compute a matrix cross-product | 0.2661 | **0.1992** | **0.73** | 2.25 |
| Solve 192 linear equations | 0.4419 | **0.3309** | **1.10** | 1.25 |
| Solve without checking conditioning | 0.2867 | **0.2363** | **0.88** | 1.07 |
| Compute a QR decomposition | 0.1314 | **0.0978** | **0.40** | 0.50 |
| Find distances between 1,000 points | **1.6110** | 7.9142 | **5.30** | 17.90 |
| Find eigenvalues | 1.4477 | **1.1480** | **3.00** | 3.20 |
| Compute a Cholesky decomposition | 0.1901 | **0.1489** | **0.90** | 1.10 |
| Find singular values | 0.1710 | **0.1662** | **0.80** | 0.90 |

## Transforms and statistics

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Transform 100,000 numbers | **0.1514** | 0.1562 | **0.43** | 0.45 |
| Take square roots of absolute values | **0.1706** | 0.5595 | **0.47** | 0.90 |
| Compute log of one plus each magnitude | 0.6046 | **0.5056** | **1.13** | 1.23 |
| Replace negative values with zero | 0.1467 | **0.1273** | **0.33** | 0.43 |
| Keep positive values | **0.0258** | 0.0262 | **0.12** | 0.14 |
| Sum squares in a loop | 0.0176 | **0.0161** | **0.30** | 0.40 |
| Apply a square root element by element | **0.0219** | 0.1363 | **0.35** | 0.40 |
| Calculate an 8,192-point Fourier spectrum | 0.1282 | **0.0983** | **0.30** | 0.33 |
| Evaluate the normal density | **0.0894** | 0.1078 | **0.27** | 0.33 |
| Evaluate normal probabilities | **0.1302** | 0.1592 | **0.30** | 0.40 |
| Compute a one-sample t statistic | **0.0300** | 0.0310 | **0.40** | 0.50 |
