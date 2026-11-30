## GNU's Encoding lattice — the primitives carry the per-element
## CHARSXP marks exactly as the arrangement; no R-level shadow.

## GNU's replicate exactly: n repetitions through sapply over integer(n),
## the nullary closure capturing expr for evaluation in the parent frame.
replicate <- function(n, expr, simplify = "array")
    sapply(integer(n), eval.parent(substitute(function(...) expr)), simplify = simplify)

