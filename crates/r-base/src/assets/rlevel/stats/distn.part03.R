# GNU's rmultinom exactly — matching do_rmultinom (stats/src/random.c) and
# nmath/rmultinom.c (PR#18693: Kahan compensated summation, integer matrix,
# FixupProb normalization, early exit when remaining_size == 0).
rmultinom <- function(n, size, prob) {
    if (length(n) > 1L) n <- length(n)
    n <- as.integer(n)
    size <- as.integer(size)
    if (length(n) == 0L || is.na(n) || n < 0L)
        stop("invalid first argument 'n'")
    if (length(size) == 0L || is.na(size) || size < 0L)
        stop("invalid second argument 'size'")
    nms <- names(prob)
    prob <- as.double(prob)
    K <- length(prob)
    if (K < 1L) stop("no positive probabilities")
    if (any(!is.finite(prob))) stop("NA in probability vector")
    if (any(prob < 0)) stop("negative probability")
    ## FixupProb accumulates in double precision even when the platform
    ## uses a wider accumulator for sum(). An ulp here can change which
    ## side of 0.5 a conditional binomial probability falls on.
    s <- 0
    for (k in seq_len(K)) s <- s + prob[k]
    if (s <= 0) stop("no positive probabilities")
    prob <- prob / s

    out <- matrix(0L, nrow = K, ncol = n)
    if (n > 0L && size > 0L) {
        if (K == 1L) {
            out[1L, ] <- size
        } else {
            ## Kahan initial total (matches rmultinom.c lines 72-81)
            p_tot_init <- 0
            p_comp_init <- 0
            for (k in seq_len(K)) {
                y <- prob[k] - p_comp_init
                t <- p_tot_init + y
                p_comp_init <- (t - p_tot_init) - y
                p_tot_init <- t
            }
            for (rep_i in seq_len(n)) {
                rem_n <- size
                p_tot <- p_tot_init
                p_comp <- p_comp_init
                done <- FALSE
                for (k in seq_len(K - 1L)) {
                    pk_raw <- prob[k]
                    if (pk_raw != 0) {
                        pp <- pk_raw / p_tot
                        xk <- if (pp < 1) as.integer(rbinom(1L, rem_n, pp)) else rem_n
                        out[k, rep_i] <- xk
                        rem_n <- rem_n - xk
                    }
                    if (rem_n <= 0L) {
                        done <- TRUE
                        break
                    }
                    y <- -pk_raw - p_comp
                    t <- p_tot + y
                    p_comp <- (t - p_tot) - y
                    p_tot <- t
                }
                if (!done) out[K, rep_i] <- rem_n
            }
        }
    }
    if (!is.null(nms)) dimnames(out) <- list(nms, NULL)
    out
}


