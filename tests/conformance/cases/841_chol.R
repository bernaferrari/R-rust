S <- matrix(c(4, 2, 2, 3), 2, 2)
R <- chol(S)
cat(paste(round(as.vector(R), 4), collapse = ","), "\n", sep = "")
inv <- chol2inv(R)
cat(paste(round(as.vector(inv), 4), collapse = ","), "\n", sep = "")
cat(paste(dim(R), collapse = ","), "\n", sep = "")

# Compare complete pivot order and numerical rank across SPD and PSD inputs.
set.seed(302)
for (n in 2:7) for (k in c(n + 1L, n - 1L)) {
    x <- crossprod(matrix(rnorm(n * k), k, n))
    for (tol in c(-1, 1e-8, 0.25)) {
        r <- suppressWarnings(chol(x, pivot = TRUE, tol = tol))
        cat(paste(c(n, k, tol, attr(r, "rank"), attr(r, "pivot")), collapse = ","), "\n", sep = "")
    }
}
