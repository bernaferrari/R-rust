# GNU's kappa exactly — the direct norm product or the exact singular
# arrangement exactly as the condition lattice arranges.
kappa <- function(z, exact = FALSE, method = c("qr", "direct"), ...) {
    method <- method[1]
    inv <- solve(z)
    if (exact) {
        vals <- .eigen_symmetric_values(z)
        sv <- sort(abs(vals), decreasing = TRUE)
        return(sv[1] / sv[length(sv)])
    }
    norm1 <- function(m) {
        nr <- nrow(m)
        nc <- ncol(m)
        best <- 0
        for (j in 1:nc) {
            acc <- 0
            for (i in 1:nr) acc <- acc + abs(m[i, j])
            if (acc > best) best <- acc
        }
        best
    }
    norm1(z) * norm1(inv)
}


