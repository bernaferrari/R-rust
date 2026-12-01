# GNU's influence.measures exactly — the hat-matrix lattice exactly as the
# arrangement arranges.
influence.measures <- function(model, ...) {
    mm <- model.matrix(model)
    n <- nrow(mm)
    xxinv <- solve(t(mm) %*% mm)
    hv <- numeric(n)
    for (i in 1:n) {
        acc <- 0
        for (a in 1:ncol(mm)) {
            for (b in 1:ncol(mm)) {
                acc <- acc + mm[i, a] * xxinv[a, b] * mm[i, b]
            }
        }
        hv[i] <- acc
    }
    infmat <- matrix(hv, n, 1)
    colnames(infmat) <- "hat"
    list(infmat = infmat)
}


