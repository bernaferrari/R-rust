.vcov.aliased <- function(aliased, vc, complete = TRUE) {
    p <- length(aliased)
    if (!complete || NROW(vc) >= p || !any(aliased)) return(vc)
    cn <- names(aliased)
    out <- matrix(NA_real_, p, p, dimnames = list(cn, cn))
    j <- which(!aliased)
    for (a in seq_along(j))
        for (b in seq_along(j)) out[j[a], j[b]] <- vc[a, b]
    out
}

# GNU's vcov exactly — the scaled crossproduct inverse exactly as the
# arrangement arranges.
vcov <- function(object, ...) UseMethod("vcov")
vcov.lm <- function(object, ...) {
    mm <- model.matrix(object)
    sig2 <- sigma(object)^2
    solve(t(mm) %*% mm) * sig2
}

