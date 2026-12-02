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

dmultinom <- function(x, size = NULL, prob, log = FALSE)
{
    K <- length(prob)
    if(length(x) != K) stop("x[] and prob[] must be equal length vectors.")
    if(any(!is.finite(prob)) || any(prob < 0) || (s <- sum(prob)) == 0)
	stop("probabilities must be finite, non-negative and not all 0")
    prob <- prob / s

    x <- as.integer(x + 0.5)
    if(any(x < 0)) stop("'x' must be non-negative")
    N <- sum(x)
    if(is.null(size)) size <- N
    else if (size != N) stop("size != sum(x), i.e. one is wrong")

    i0 <- prob == 0
    if(any(i0)) {
	if(any(x[i0] != 0))
            ##  prob[j] ==0 and x[j] > 0 ==>  "impossible" => P = 0
	    return(if(log)-Inf else 0)
	## otherwise : 'all is fine': prob[j]= 0 = x[j] ==> drop j and continue
	if(all(i0)) return(if(log)0 else 1)
	## else
	x <- x[!i0]
	prob <- prob[!i0]
    }
    r <- lgamma(size+1) + sum(x*log(prob) - lgamma(x+1))
    if(log) r else exp(r)
}
