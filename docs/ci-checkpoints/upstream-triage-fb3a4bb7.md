# GNU R upstream triage at `fb3a4bb7`

The complete pinned GNU R inventory ran on the candidate. It recorded
**16 passes, 39 failures, and 30 declared skips** across 85 entries. The
`e028b4a1` run recorded 15 passes, 40 failures, and 30 skips. The same
inventory and skip declarations were used. The complex arithmetic slice
now passes, and three whole drivers get past their previous failure or
output difference.
[Release verification](rove-release-signoff-fb3a4bb7.json)

The order below puts incorrect results and silent data changes before
missing entry points and transcript discrepancies. Each row describes the
first observed difference from the pinned GNU R run. Some drivers can
expose additional independent issues after that difference is repaired.

## Numerical values and reproducibility

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `011_complex_arithmetic_identities.R` | Complex tangent differed from the real and imaginary reconstruction of the identity. | pass |
| `complex.R` | Polar construction with an ordinary NaN returned the complex NA sentinel. The constructor and complex math now keep those cases distinct. The original NaN assertion now passes and the driver exits successfully. The exact transcript still differs, beginning with complex matrix precision and padding. | fail |
| `arith.R` | The first polyroot comparison differs in both the small imaginary residual and its printed precision. | fail |
| `d-p-q-r-tests.R` | The discrete distribution cumulative probability disagrees with the sum of its point probabilities. | fail |
| `d-p-q-r-tst-2.R` | The integral of the noncentral beta density misses the normalization tolerance. | fail |
| `p-qbeta-strict-tst.R` | The probability and quantile round trips differ at the near-zero tail checks. | fail |
| `r-strict-tst.R` | The leading timing-output format differs. The driver also covers RNG results and diagnostics, which need independent comparison once that noise is removed. | fail |
| `p-r-random-tests.R` | The missing RNGversion() entry point blocks historical seed and distribution checks. | fail |
| `arith-true.R` | The gamma pole diagnostic becomes an error in a warning-sensitive driver. Compare the returned NaNs and conditions independently. | fail |

## Calendar and time zones

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `datetime.R` | The NA mask for calendar input does not match GNU R. | fail |
| `datetime2.R` | The .Date() constructor is missing, blocking numeric date boundary checks. | fail |
| `datetime3.R` | POSIX conversion loses the dimensions this driver expects on the converted result. | fail |
| `datetime4.R` | The Pacific/Kiritimati zone attributes differ from the host oracle. | fail |
| `datetime5.R` | The malformed timestamp input reaches the wrong POSIX parsing or condition path. | fail |
| `timezone.R` | Sys.timezone() is missing. | fail |

## Data, text bytes and evaluation

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `structure.R` | Real factor codes stayed doubles after structure() assigned the factor class. The original driver now reports integer storage and TRUE for factor equality. A final visible list() from options(op) still differs from GNU R. | fail |
| `simple-true.R` | The supposedly length-eight sequence has seven elements because seq() ignores the partial length argument. The exact length.out spelling yields matching data. The whole transcript also contains extra visible values. | fail |
| `utf8.R` | intToUtf8(..., multiple = TRUE) does not yield NA for surrogate and out-of-range inputs. A focused boundary comparison also found that the optional surrogate-pair argument is unsupported. | fail |
| `reg-IO.R` | readLines() merged CR-separated lines. The driver separately exercises the output and behavior of source(echo = TRUE). CR-delimited records now appear correctly in the original driver. The first remaining difference is missing source(echo = TRUE) prompts and values. | fail |
| `eval-etc.R` | withAutoprint() and source(expr = ..., echo = TRUE) disagree on their returned last value or visibility as compared by identical(). | fail |

## Evaluator, dispatch and native registration

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `conditions.R` | withCallingHandlers() rejects the unnamed expression used to exercise global handler ordering. | fail |
| `method-dispatch.R` | The S4 @ operator fails to dispatch the foo-class method. | fail |
| `classes-methods.R` | The missing .getNamespace() entry point blocks class and method tests. | fail |
| `reg-S4.R` | The missing trace() entry point blocks S4 tracing and cleanup coverage. | fail |
| `reg-tests-1d.R` | Replacing a function body produces an error after the warning where the driver expects a warning and successful continuation. | fail |
| `ok-errors.R` | options(catch.script.errors = NA) fails to raise the expected error, preventing the continuation checks. | fail |
| `012_primitive_accounting_smoke.R` | args() is missing, so the curated primitive signature check stops at base::sum. | fail |
| `primitives.R` | The expected primitive formal signatures or entries are missing from the runtime inventory. | fail |
| `iconv.R` | The tools native routine Renctest fails to resolve, preventing the entire encoding driver from running to completion. | fail |

## Model terms and PDF device options

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `lm-tests.R` | predict.glm(type = "terms") is unsupported. | fail |
| `reg-plot-latin1.R` | pdf() rejects encoding, paper and useDingbats. Artifact comparisons still need to cover the actual encoding and paper behavior. | fail |
| `reg-tests-1a.R` | pdf() rejects the requested ISOLatin1 encoding before later expressions run. | fail |
| `reg-tests-1b.R` | pdf() rejects the requested ISOLatin1 encoding before later expressions run. | fail |
| `reg-tests-1c.R` | pdf() rejects the requested ISOLatin1 encoding before later expressions run. | fail |

## Printing and demo execution

| Driver or slice | First observed difference and candidate evidence | Result |
| --- | --- | --- |
| `print-tests.R` | Invalid print settings fail to raise the expected error condition. | fail |
| `010_structure_attribute_remap.R` | The attribute-remapping warning text matches, but the recorded call and presentation differ. | fail |
| `datasets.R` | str() reports numeric vectors instead of showing time-series metadata. | fail |
| `demos.R` | Demo script output is absent from the captured stream. | fail |
| `demos2.R` | Package lookup fails on the default empty package name when the demo enumerates available scripts. | fail |
| `iec60559.R` | The first transcript difference omits a formatted zero. Compare the remaining negative-zero output separately from the underlying IEEE values. | fail |

## Verification

The complex arithmetic slice exercises both parts of the tangent identity.
The focused constructor regression distinguishes ordinary NaNs from
complex NA and checks recycling, complex magnitude, and the infinite
exponential at zero angle on native and production Wasm. The focused
line-reading regression checks mixed line endings in both filenames and
open connections, including successive bounded reads. The upstream tests
were run without modifying their drivers. The complete receipt names all
30 declared skips and records the source and pinned GNU R manifests.
