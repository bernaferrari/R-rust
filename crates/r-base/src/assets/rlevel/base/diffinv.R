# GNU's diffinv exactly as the integration recursion arranges: the inverse
# of diff, reconstructing cumulative sums within the lag structure.
diffinv <- function(x, ...) UseMethod("diffinv")
diffinv.default <- function(x, lag = 1, differences = 1, xi, ...) {
    lag <- as.integer(lag); differences <- as.integer(differences)
    if (lag < 1L || differences < 1L) stop("bad value for 'lag' or 'differences'")
    if (missing(xi)) xi <- rep(0., lag * differences)
    n <- length(x)
    for (d in seq_len(differences)) {
        # one integration pass exactly as intgrt_vec arranges: the series
        # extends by lag initial values, each position accumulating within
        # its lag-interleaved lane.
        m <- length(x)
        xi_d <- if (d == 1) xi[seq_len(lag)] else rep(0., lag)
        # interleaved lanes directly
        out <- numeric(m + lag)
        for (l in seq_len(lag)) {
            positions <- seq(l, m + lag, by = lag)
            src_positions <- seq(l, m, by = lag)
            acc <- xi_d[l]
            out[l] <- acc
            for (j in seq_along(src_positions)) {
                acc <- acc + x[src_positions[j]]
                out[l + j * lag] <- acc
            }
        }
        x <- out
    }
    x
}

