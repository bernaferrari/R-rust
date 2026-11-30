# GNU's Pair exactly — the paired vector lattice exactly as the
# arrangement arranges.
Pair <- function(x, y) {
    structure(c(x, y), class = "Pair")
}

