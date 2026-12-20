# R.rs, GNU R and webR on 57 shared tasks

[Back to the overview](../README.md#benchmarks) · [Native measurements](native-benchmarks.csv) · [Browser measurements](webr-benchmarks.csv) · [Reproduce the tests](performance.md)

Each number is the median time in **milliseconds per call** across three runs on an Apple M2 Max. The <ins>**lower time**</ins> is underlined in each pair. Both times are underlined when they tie at the published precision.

| Environment | R.rs faster | Equal | Other engine faster |
| --- | ---: | ---: | ---: |
| Native vs GNU R | 30 | 0 | 27 |
| Browser vs webR | 56 | 1 | 0 |

Of the 56 browser wins, 55 exceeded 5%. The [native suite](performance.md#native-gnu-r-and-openblas) includes another 26 tasks, bringing the full count to 51 wins in 83.

## How to read the numbers

- **Native** compares R.rs at `5816ae07a` with GNU R 4.6.2 using single-threaded OpenBLAS. Each run measured seven batches after three warmups.
- **Browser** compares the current default profile (the speed-optimized “Slim” column in the CSV) at `755891734` with webR 0.6.1 in Chromium. Each run measured nine batches after three warmups. Both engines ran in workers.
- The two suites used the same [inputs and tasks](../website/scripts/benchmark-cases.mjs) in separate sessions. Browser times include parsing, checksums and a worker round trip. Native times exclude those costs. Compare the two native columns with each other and the two browser columns with each other.
- Both suites checked the results before reporting timings. Startup, installation and downloads are excluded. Small differences can change with machine load and timer resolution.

## Data and text

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Read a 1,000-row CSV | 0.2520 | <ins>**0.2450**</ins> | <ins>**1.20**</ins> | 1.40 |
| Filter a table by key | <ins>**0.0230**</ins> | 0.0248 | <ins>**0.13**</ins> | 0.22 |
| Join 1,000 rows to a lookup table | <ins>**0.0548**</ins> | 0.4712 | <ins>**1.30**</ins> | 2.00 |
| Find distinct values | <ins>**0.4472**</ins> | 0.8407 | <ins>**1.10**</ins> | 2.90 |
| Sort 100,000 numbers | <ins>**1.3828**</ins> | 2.1103 | <ins>**2.40**</ins> | 3.53 |
| Get the sorting order | <ins>**1.1223**</ins> | 1.7043 | <ins>**2.10**</ins> | 2.47 |
| Match 10,000 values to their positions | <ins>**0.0476**</ins> | 0.1514 | <ins>**0.25**</ins> | 0.50 |
| Flag duplicate values | <ins>**0.0433**</ins> | 0.0814 | <ins>**0.17**</ins> | 0.30 |
| Search text with a regular expression | <ins>**0.0615**</ins> | 0.1192 | <ins>**0.20**</ins> | 0.30 |
| Replace digits and measure string lengths | <ins>**0.0934**</ins> | 0.3265 | <ins>**0.30**</ins> | 0.65 |
| Count fields in delimited strings | <ins>**0.0100**</ins> | 0.1293 | <ins>**0.20**</ins> | 0.35 |
| Encode strings as categories | <ins>**0.2169**</ins> | 0.3986 | <ins>**0.55**</ins> | 0.65 |

## Summaries and groups

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Sum 100,000 numbers | <ins>**0.0931**</ins> | 0.1546 | <ins>**0.25**</ins> | 1.57 |
| Compute the mean | <ins>**0.1861**</ins> | 0.1864 | <ins>**0.26**</ins> | 4.30 |
| Compute the standard deviation | 0.3474 | <ins>**0.3450**</ins> | <ins>**1.11**</ins> | 10.11 |
| Find the median of 10,000 values | <ins>**0.0521**</ins> | 0.0834 | <ins>**0.20**</ins> | 0.32 |
| Calculate quartiles | <ins>**1.7445**</ins> | 1.9226 | <ins>**2.23**</ins> | 2.50 |
| Correlate 16 columns | <ins>**0.1773**</ins> | 0.1999 | <ins>**2.10**</ins> | 10.30 |
| Compute a running total | 0.1048 | <ins>**0.0986**</ins> | <ins>**0.28**</ins> | 2.05 |
| Count observations in each group | <ins>**0.0199**</ins> | 0.0250 | <ins>**0.23**</ins> | <ins>**0.23**</ins> |
| Average values by group | 0.0832 | <ins>**0.0672**</ins> | <ins>**0.55**</ins> | 0.65 |
| Sum values by group | 0.0264 | <ins>**0.0239**</ins> | <ins>**0.20**</ins> | 0.27 |
| Average a table column by group | 0.4755 | <ins>**0.4003**</ins> | <ins>**2.00**</ins> | 2.40 |
| Apply a mean function to each column | 0.1438 | <ins>**0.1397**</ins> | <ins>**1.00**</ins> | 1.50 |
| Calculate column means directly | <ins>**0.0096**</ins> | 0.0162 | <ins>**0.15**</ins> | 0.35 |
| Calculate row sums | 0.0098 | <ins>**0.0081**</ins> | <ins>**0.15**</ins> | 0.40 |

## Models and predictions

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Fit a line to 1,000 points | 0.2503 | <ins>**0.2066**</ins> | <ins>**0.82**</ins> | 1.20 |
| Fit a line from a prepared matrix | <ins>**0.0347**</ins> | 0.0363 | <ins>**0.18**</ins> | 0.22 |
| Fit a line using a data frame | 0.2171 | <ins>**0.1957**</ins> | <ins>**0.66**</ins> | 1.08 |
| Fit a model with three predictors | <ins>**0.2599**</ins> | 0.2705 | <ins>**0.68**</ins> | 1.34 |
| Combine group and numeric predictors | 0.3495 | <ins>**0.3366**</ins> | <ins>**1.10**</ins> | 1.73 |
| Fit a model with a log predictor | 0.2638 | <ins>**0.2133**</ins> | <ins>**0.68**</ins> | 1.10 |
| Fit a weighted line | 0.2816 | <ins>**0.2504**</ins> | <ins>**0.77**</ins> | 1.18 |
| Fit a line to a subset | 0.2322 | <ins>**0.2033**</ins> | <ins>**0.90**</ins> | 1.25 |
| Fit a logistic regression | 1.4045 | <ins>**1.2758**</ins> | <ins>**3.50**</ins> | 3.90 |
| Predict 1,000 new values | <ins>**0.0899**</ins> | 0.1086 | <ins>**0.67**</ins> | 0.70 |
| Smooth a curve through 1,000 points | <ins>**1.6320**</ins> | 2.6040 | <ins>**6.00**</ins> | 8.10 |

## Matrix calculations

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Multiply two 192 × 192 matrices | 0.3940 | <ins>**0.3529**</ins> | <ins>**1.40**</ins> | 2.75 |
| Compute a matrix cross-product | 0.2661 | <ins>**0.1992**</ins> | <ins>**0.73**</ins> | 2.25 |
| Solve 192 linear equations | 0.4419 | <ins>**0.3309**</ins> | <ins>**1.03**</ins> | 1.25 |
| Solve without checking conditioning | 0.2867 | <ins>**0.2363**</ins> | <ins>**0.85**</ins> | 1.07 |
| Compute a QR decomposition | 0.1314 | <ins>**0.0978**</ins> | <ins>**0.37**</ins> | 0.50 |
| Find distances between 1,000 points | <ins>**1.6110**</ins> | 7.9142 | <ins>**5.20**</ins> | 17.90 |
| Find eigenvalues | 1.4477 | <ins>**1.1480**</ins> | <ins>**2.90**</ins> | 3.20 |
| Compute a Cholesky decomposition | 0.1901 | <ins>**0.1489**</ins> | <ins>**0.95**</ins> | 1.10 |
| Find singular values | 0.1710 | <ins>**0.1662**</ins> | <ins>**0.80**</ins> | 0.90 |

## Transforms and statistics

| Task | R.rs native | GNU R native | R.rs browser | webR browser |
| --- | ---: | ---: | ---: | ---: |
| Transform 100,000 numbers | <ins>**0.1514**</ins> | 0.1562 | <ins>**0.41**</ins> | 0.45 |
| Take square roots of absolute values | <ins>**0.1706**</ins> | 0.5595 | <ins>**0.50**</ins> | 0.90 |
| Compute log of one plus each magnitude | 0.6046 | <ins>**0.5056**</ins> | <ins>**1.15**</ins> | 1.23 |
| Replace negative values with zero | 0.1467 | <ins>**0.1273**</ins> | <ins>**0.30**</ins> | 0.43 |
| Keep positive values | <ins>**0.0258**</ins> | 0.0262 | <ins>**0.12**</ins> | 0.14 |
| Sum squares in a loop | 0.0176 | <ins>**0.0161**</ins> | <ins>**0.25**</ins> | 0.40 |
| Apply a square root element by element | <ins>**0.0219**</ins> | 0.1363 | <ins>**0.35**</ins> | 0.40 |
| Calculate an 8,192-point Fourier spectrum | 0.1282 | <ins>**0.0983**</ins> | <ins>**0.27**</ins> | 0.33 |
| Evaluate the normal density | <ins>**0.0894**</ins> | 0.1078 | <ins>**0.27**</ins> | 0.33 |
| Evaluate normal probabilities | <ins>**0.1302**</ins> | 0.1592 | <ins>**0.30**</ins> | 0.40 |
| Compute a one-sample t statistic | <ins>**0.0300**</ins> | 0.0310 | <ins>**0.35**</ins> | 0.50 |
