# GNU's symnum exactly — the corr-default symbolic arrangement with the
# lower-triangular blanking and diagonal show.max exactly as the lattice
# arranges.
symnum <- function(x, cutpoints = c(0.3, 0.6, 0.8, 0.9, 0.95),
                   symbols = c(" ", ".", ",", "+", "*", "B"), corr = TRUE, ...) {
    cps <- c(0, sort(cutpoints), 1)
    syms <- function(v) {
        v <- abs(v)
        idx <- 1
        for (bi in 1:(length(cps) - 1)) {
            if (v >= cps[bi] && v <= cps[bi + 1]) {
                idx <- bi
                break
            }
            idx <- bi + 1
        }
        symbols[min(idx, length(symbols))]
    }
    if (is.matrix(x)) {
        nr <- nrow(x)
        nc <- ncol(x)
        out <- matrix("", nr, nc)
        for (i in 1:nr) {
            for (j in 1:nc) {
                if (i == j && abs(x[i, j] - 1) < 1e-8) {
                    out[i, j] <- "1"
                } else if (j > i) {
                    out[i, j] <- ""
                } else {
                    out[i, j] <- syms(x[i, j])
                }
            }
        }
        return(noquote(out))
    }
    syms(x)
}

