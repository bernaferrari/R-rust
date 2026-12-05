# GNU's chol arrangement exactly — the UseMethod generic delegating to
# chol.default, the LINPACK defunct error, complex rejection, and the
# .Internal(La_chol) semantics carried inline exactly as Lapack.c
# arranges them: the unblocked upper factorization detecting
# non-positive pivots at the exact failing minor exactly as dpotrf
# reports them, and the pivoted dpstrf lattice answering the pivot and
# rank attributes with the rank-deficiency warning exactly as the
# oracle arranges.
chol <- function(x, ...) UseMethod("chol")

chol.default <- function(x, pivot = FALSE, LINPACK = FALSE, tol = -1, ...)
{
    if (!missing(LINPACK))
        stop("the LINPACK argument has been defunct since R 3.1.0")
    if (is.complex(x))
        stop("complex matrices not permitted at present")

    x <- as.matrix(x)
    n <- nrow(x)
    if (n != ncol(x)) stop("'a' must be a square matrix")
    if (n <= 0) stop("'a' must have dims > 0")

    if (!pivot) {
        ## dpotf2 "U" exactly: the diagonal reading the dot-product then
        ## single-subtraction arrangement, the off-diagonals dividing the
        ## same arrangement, non-positive or non-finite pivots reporting
        ## the failing minor exactly as dpotrf answers info.
        R <- matrix(0, n, n)
        for (j in seq_len(n)) {
            s <- if (j > 1) sum(R[1:(j - 1), j] * R[1:(j - 1), j]) else 0
            ajj <- x[j, j] - s
            if (is.na(ajj) || ajj <= 0)
                stop(sprintf("the leading minor of order %d is not positive", j))
            R[j, j] <- sqrt(ajj)
            if (j < n) for (i in (j + 1):n) {
                ## upper storage: row j entries across columns exactly as
                ## the transposed arrangement reads column i's products
                s2 <- if (j > 1) sum(R[1:(j - 1), j] * R[1:(j - 1), i]) else 0
                R[j, i] <- (x[j, i] - s2) / R[j, j]
            }
        }
        R
    } else {
        ## dpstrf "U" exactly: complete pivoting on the running diagonal
        ## estimates, the first maximal winning ties exactly as LAPACK's
        ## strict-greater search arranges, factorization proceeding in
        ## pivot order with the factor written in permuted columns, rank
        ## detection against the tolerance floor exactly as LAPACK
        ## arranges, the rank-deficiency warning and the pivot/rank
        ## attributes exactly as Lapack.c attaches them.
        ajj <- as.double(diag(x))
        pvt <- seq_len(n)
        work <- x
        R <- matrix(0, n, n)
        dstop <- if (tol < 0) {
            mx <- max(ajj)
            n * .Machine$double.eps * mx
        } else tol
        rank <- n
        stopped <- FALSE
        k <- 1L
        while (k <= n && !stopped) {
            best <- k
            for (i in k:n) if (ajj[pvt[i]] > ajj[pvt[best]]) best <- i
            if (is.na(ajj[pvt[best]]) || ajj[pvt[best]] <= dstop) {
                rank <- k - 1L
                stopped <- TRUE
            } else {
                if (best != k) {
                    tmp <- pvt[k]; pvt[k] <- pvt[best]; pvt[best] <- tmp
                    if (k > 1L) {
                        tmpR <- R[seq_len(k - 1L), k]
                        R[seq_len(k - 1L), k] <- R[seq_len(k - 1L), best]
                        R[seq_len(k - 1L), best] <- tmpR
                    }
                }
                kk <- pvt[k]
                s <- if (k > 1) sum(R[1:(k - 1), k] * R[1:(k - 1), k]) else 0
                acc <- x[kk, kk] - s
                if (is.na(acc) || acc <= 0) {
                    rank <- k - 1L
                    stopped <- TRUE
                } else {
                    R[k, k] <- sqrt(acc)
                    if (k < n) {
                        for (jj in (k + 1):n) {
                            jcol <- pvt[jj]
                            s2 <- if (k > 1) sum(R[1:(k - 1), k] * R[1:(k - 1), jj]) else 0
                            R[k, jj] <- (x[kk, jcol] - s2) / R[k, k]
                        }
                        for (jj in (k + 1):n) {
                            jcol <- pvt[jj]
                            ajj[jcol] <- x[jcol, jcol] - sum(R[seq_len(k), jj]^2)
                        }
                    }
                    k <- k + 1L
                }
            }
        }
        ## zero the trailing upper triangle beyond rank exactly as
        ## Lapack.c arranges
        if (rank < n) for (j in (rank + 1L):n) for (i in (rank + 1L):j) {
            R[i, j] <- 0
        }
        if (rank < n)
            warning("the matrix is either rank-deficient or not positive definite")
        dn <- dimnames(x)
        if (!is.null(dn) && !is.null(dn[[2L]])) {
            dn[[2L]] <- dn[[2L]][pvt]
            dimnames(R) <- dn
        }
        attr(R, "pivot") <- pvt
        attr(R, "rank") <- rank
        R
    }
}

# GNU's chol2inv exactly — the inverse from the Cholesky factor exactly as
# the backsolve arrangement arranges.
chol2inv <- function(x, size = NCOL(x), LINPACK = FALSE) {
    if (!missing(LINPACK))
        stop("the LINPACK argument has been defunct since R 3.1.0")
    ## GNU's La_chol2inv contract exactly: vectors are square Cholesky
    ## factors of order size, while matrix input uses its leading size
    ## columns.  NCOL(vector) is one, so chol2inv(2) is valid.
    n <- size
    if (length(n) == 0L || is.na(n) || n < 1L)
        stop("invalid 'size'")
    if (!is.matrix(x)) x <- matrix(x, length(x), n)
    Ri <- matrix(0, n, n)
    for (j in 1:n) {
        for (i in j:1) {
            if (i == j) {
                Ri[i, j] <- 1 / x[i, i]
            } else {
                acc <- 0
                for (k in (i + 1):j) acc <- acc + x[i, k] * Ri[k, j]
                Ri[i, j] <- -acc / x[i, i]
            }
        }
    }
    Ri %*% t(Ri)
}
