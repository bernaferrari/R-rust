# GNU's Wilcoxon distribution lattice exactly — the subset-counting
# recurrences exactly as the dynamic programming arrangements compute
# them, the count divided by the arrangement total.
.cwilcox <- function(k, m, n, memo) {
    if (k < 0 || m < 0 || n < 0) return(0)
    if (m == 0 || n == 0) return(if (k == 0) 1 else 0)
    key <- paste(k, m, n, sep = ",")
    if (exists(key, envir = memo, inherits = FALSE)) return(get(key, envir = memo, inherits = FALSE))
    v <- .cwilcox(k - n, m - 1, n, memo) + .cwilcox(k, m, n - 1, memo)
    assign(key, v, envir = memo)
    v
}
pwilcox <- function(q, m, n, lower.tail = TRUE, log.p = FALSE) {
    # GNU's vectorized lattice exactly — the elementwise arrangement
    # exactly as the distribution lattice arranges.
    len <- max(length(q), length(m), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        qi <- q[((i - 1) %% length(q)) + 1]
        mi <- m[((i - 1) %% length(m)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- choose(mi + ni, mi)
        cum <- 0
        qq <- floor(qi)
        for (k in 0:qq) cum <- cum + .cwilcox(k, mi, ni, memo)
        pi <- cum / total
        if (!lower.tail) {
            cum2 <- 0
            lo <- qq + 1
            hi <- mi * ni
            if (lo <= hi) for (k in lo:hi) cum2 <- cum2 + .cwilcox(k, mi, ni, memo)
            pi <- cum2 / total
        }
        out[i] <- pi
    }
    if (log.p) log(out) else out
}
.csignrank <- function(k, n, memo) {
    if (k < 0) return(0)
    if (n == 0) return(if (k == 0) 1 else 0)
    key <- paste(k, n, sep = ",")
    if (exists(key, envir = memo, inherits = FALSE)) return(get(key, envir = memo, inherits = FALSE))
    v <- .csignrank(k, n - 1, memo) + .csignrank(k - n, n - 1, memo)
    assign(key, v, envir = memo)
    v
}
