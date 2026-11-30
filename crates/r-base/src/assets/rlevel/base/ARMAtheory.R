# GNU's ARMAtoMA exactly as the psi-weight recursion arranges.
ARMAtoMA <- function(ar = numeric(0), ma = numeric(0), lag.max) {
    p <- length(ar); q <- length(ma)
    if (!p && !q) stop("either 'ar' or 'ma' must be supplied")
    psi <- numeric(lag.max)
    for (j in seq_len(lag.max)) {
        acc <- if (j <= q) ma[j] else 0
        for (i in seq_len(p)) {
            if (j - i >= 1) {
                acc <- acc + ar[i] * (if (j - i == 1) 1 else psi[j - i - 1 + 1])
            }
        }
        # correct indexing: psi_0 = 1, psi_j = sum_i ar_i psi_{j-i} + ma_j
        acc <- if (j <= q) ma[j] else 0
        for (i in seq_len(p)) {
            k <- j - i
            if (k == 0) acc <- acc + ar[i]
            else if (k > 0) acc <- acc + ar[i] * psi[k]
        }
        psi[j] <- acc
    }
    psi
}

# GNU's ARMAacf exactly as the theoretical autocorrelation arranges: the
# initial values solved from the linear system, then the AR recursion.
ARMAacf <- function(ar = numeric(), ma = numeric(), lag.max = r, pacf = FALSE)
{
    p <- length(ar)
    q <- length(ma)
    if (!p && !q)
        stop("empty model supplied")
    r <- max(p, q + 1)
    if (p > 0) {
        if (r > 1) {
            if (r > p) {
                ar <- c(ar, rep(0, r - p))
                p <- r
            }
            p1 <- p + 1L
            p2.1 <- p + p1
            A <- matrix(0, p1, p2.1)
            ind <- seq_len(p1)
            ind <- as.matrix(expand.grid(ind, ind))[, 2L:1L]
            ind[, 2] <- ind[, 1L] + ind[, 2L] - 1L
            A[ind] <- c(1, -ar)
            A[, 1L:p] <- A[, 1L:p] + A[, p2.1:(p + 2L)]
            rhs <- c(1, rep(0, p))
            if (q > 0) {
                psi <- c(1, ARMAtoMA(ar, ma, q))
                theta <- c(1, ma, rep(0, q + 1L))
                for (k in 1L + 0:q) rhs[k] <- sum(psi * theta[k +
                  0:q])
            }
            ind <- p1:1
            Acf <- solve(A[ind, ind], rhs)
            Acf <- Acf[-1L]/Acf[1L]
        }
        else Acf <- ar
        if (lag.max > p) {
            xx <- rep(0, lag.max - p)
            Acf <- c(Acf, filter(xx, ar, "recursive", init = rev(Acf)))
        }
        Acf <- c(1, Acf[1L:lag.max])
    }
    else if (q > 0) {
        x <- c(1, ma)
        Acf <- filter(c(x, rep(0, q)), rev(x), sides = 1)[-(1L:q)]
        if (lag.max > q)
            Acf <- c(Acf, rep(0, lag.max - q))
        Acf <- Acf/Acf[1L]
    }
    names(Acf) <- 0:lag.max
    if (pacf)
        drop(.Call(C_pacf1, Acf, lag.max))
    else Acf
}


