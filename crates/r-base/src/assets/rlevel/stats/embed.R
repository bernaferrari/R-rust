# GNU's embed exactly — the lagged matrix lattice where column j holds x
# shifted by j-1 exactly as the embedding dimension arranges.
embed <- function(x, dimension) {
    n <- length(x)
    m <- n - dimension + 1
    out <- matrix(0, m, dimension)
    for (j in 1:dimension) {
        for (i in 1:m) {
            out[i, j] <- x[i + dimension - j]
        }
    }
    out
}


