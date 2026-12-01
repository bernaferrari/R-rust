# GNU's density lattice exactly — the single-arrangement counts divided
# by the arrangement total exactly as the distribution mass arranges.
dsignrank <- function(x, n, log = FALSE) {
    len <- max(length(x), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        xi <- x[((i - 1) %% length(x)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- 2^ni
        qq <- floor(xi)
        maxk <- ni * (ni + 1) / 2
        out[i] <- if (qq < 0 || qq > maxk || qq != xi) 0 else .csignrank(qq, ni, memo) / total
    }
    if (log) log(out) else out
}
dwilcox <- function(x, m, n, log = FALSE) {
    len <- max(length(x), length(m), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        xi <- x[((i - 1) %% length(x)) + 1]
        mi <- m[((i - 1) %% length(m)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- choose(mi + ni, mi)
        qq <- floor(xi)
        out[i] <- if (qq < 0 || qq > mi * ni || qq != xi) 0 else .cwilcox(qq, mi, ni, memo) / total
    }
    if (log) log(out) else out
}
psignrank <- function(q, n, lower.tail = TRUE, log.p = FALSE) {
    # GNU's vectorized lattice exactly — the elementwise arrangement
    # recycling exactly as the distribution lattice arranges, the upper
    # tail exclusive exactly as the recurrence arrangement arranges.
    len <- max(length(q), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        qi <- q[((i - 1) %% length(q)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- 2^ni
        qq <- floor(qi)
        maxk <- ni * (ni + 1) / 2
        cum <- 0
        if (lower.tail) {
            if (qq >= 0) for (k in 0:min(qq, maxk)) cum <- cum + .csignrank(k, ni, memo)
        } else {
            # the exclusive arrangement guarded exactly — the colon lattice
            # descends when the range empties, corrupting the boundary sum
            lo <- max(qq + 1, 0)
            if (lo <= maxk) for (k in lo:maxk) cum <- cum + .csignrank(k, ni, memo)
        }
        out[i] <- cum / total
    }
    if (log.p) log(out) else out
}
