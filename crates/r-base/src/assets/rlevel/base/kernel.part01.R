# GNU's kernel exactly — the tskernel arrangement with the classed
# coefficient/member lattice. The daniell kernel is the centered moving
# average weights.
kernel <- function(type = c("daniel", "modified.daniel", "daniell",
                            "modified.daniell"), m = 1, ...) {
    type <- match.arg(type, c("daniel", "modified.daniel", "daniell",
                              "modified.daniell"))
    w <- rep(1 / (2 * m + 1), m + 1)
    structure(list(coef = w, m = m, type = type), class = "tskernel")
}

is.tskernel <- function(x) inherits(x, "tskernel")

