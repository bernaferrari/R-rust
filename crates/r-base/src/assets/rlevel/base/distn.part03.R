# GNU's rmultinom exactly — the conditional binomial chain exactly as the
# arrangement arranges.
rmultinom <- function(n, size, prob) {
    K <- length(prob)
    out <- matrix(0, K, n)
    for (rep_i in 1:n) {
        remaining_size <- size
        remaining_prob <- sum(prob)
        for (k in 1:(K - 1)) {
            pk <- prob[k] / remaining_prob
            xk <- rbinom(1, remaining_size, pk)
            out[k, rep_i] <- xk
            remaining_size <- remaining_size - xk
            remaining_prob <- remaining_prob - prob[k]
        }
        out[K, rep_i] <- remaining_size
    }
    out
}


