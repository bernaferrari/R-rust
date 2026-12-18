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

# GNU's vcov exactly — delegating vcov.lm to summary.lm so rank-deficient
# (aliased) and weighted fits use QR's cov.unscaled and .vcov.aliased.
vcov <- function(object, ...) UseMethod("vcov")
vcov.lm <- function(object, complete = TRUE, ...) {
    vcov.summary.lm(summary.lm(object, ...), complete = complete)
}
vcov.summary.lm <- function(object, complete = TRUE, ...) {
    .vcov.aliased(object$aliased, object$sigma^2 * object$cov.unscaled,
                  complete = complete)
}

