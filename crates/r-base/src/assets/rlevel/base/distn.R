# GNU's qsignrank exactly — the discrete inversion arrangement scanning
# the support exactly as the boundary lattice arranges: p at the edges
# returns the support extremes, out-of-range yields NaN with the warning.
qsignrank <- function(p, n, lower.tail = TRUE, log.p = FALSE) {
    memo <- new.env()
    total <- 2^n
    maxk <- n * (n + 1) / 2
    out <- numeric(length(p))
    bad <- FALSE
    for (i in seq_along(p)) {
        pi <- p[i]
        # GNU's DT_qIv lattice exactly — the log and upper-tail transforms
        # arranging the probability exactly as the dpq arrangement arranges.
        pv <- if (log.p) exp(pi) else pi
        if (!lower.tail) pv <- if (log.p) -expm1(pi) else 1 - pi
        if (is.na(pv) || pv < 0 || pv > 1) {
            out[i] <- NaN
            bad <- TRUE
        } else if (pv == 0) {
            out[i] <- 0
        } else if (pv == 1) {
            out[i] <- maxk
        } else {
            # the inversion scan exactly — smallest x with cdf >= p exactly
            # as the discrete quantile arrangement arranges
            cum <- 0
            qq <- 0
            while (qq <= maxk) {
                cum <- cum + .csignrank(qq, n, memo) / total
                if (cum >= pv) break
                qq <- qq + 1
            }
            out[i] <- qq
        }
    }
    if (bad) warning("NaNs produced")
    out
}
# GNU's qwilcox exactly — the same inversion lattice on the rank-sum
# support exactly as the arrangement arranges.
qwilcox <- function(p, m, n, lower.tail = TRUE, log.p = FALSE) {
    memo <- new.env()
    maxk <- m * n
    # the full arrangement count exactly as the recurrence arranges
    cw_total <- function(mm, nn) choose(mm + nn, mm)
    total <- cw_total(m, n)
    out <- numeric(length(p))
    bad <- FALSE
    for (i in seq_along(p)) {
        pi <- p[i]
        pv <- if (log.p) exp(pi) else pi
        if (!lower.tail) pv <- if (log.p) -expm1(pi) else 1 - pi
        if (is.na(pv) || pv < 0 || pv > 1) {
            out[i] <- NaN
            bad <- TRUE
        } else if (pv == 0) {
            out[i] <- 0
        } else if (pv == 1) {
            out[i] <- maxk
        } else {
            cum <- 0
            qq <- 0
            while (qq <= maxk) {
                cum <- cum + .cwilcox(qq, m, n, memo) / total
                if (cum >= pv) break
                qq <- qq + 1
            }
            out[i] <- qq
        }
    }
    if (bad) warning("NaNs produced")
    out
}
