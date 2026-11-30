# GNU's weighted.residuals exactly — the weighted arrangement scaling
# exactly as the lm weights lattice arranges.
weighted.residuals <- function(obj, drop0 = TRUE) {
    w <- obj$weights
    r <- residuals(obj)
    if (is.null(w)) return(r)
    r * sqrt(w)
}
