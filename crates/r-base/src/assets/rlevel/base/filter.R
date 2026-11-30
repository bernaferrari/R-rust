# GNU's filter exactly — the moving-average convolution with the filter
# coefficients centered, NA propagating exactly as the filter edges arrange.
filter <- function(x, filter, method = "convolution", sides = 2, circular = FALSE, init = NULL) {
    f <- length(filter)
    n <- length(x)
    if (method == "recursive") {
        # GNU's exact recursion: y[t] = x[t] + sum_j filter[j] * y[t - j],
        # the pre-series values reading init in reverse time order exactly
        # as the documentation arranges — init[1] answering y[0].
        out <- numeric(n)
        for (l in 1:n) {
            tmp <- x[l]
            for (j in 1:f) {
                ll <- l - j
                if (ll >= 1) {
                    tmp <- tmp + filter[j] * out[ll]
                } else if (!is.null(init) && (1 - ll) <= length(init)) {
                    tmp <- tmp + filter[j] * init[1 - ll]
                }
            }
            out[l] <- tmp
        }
    } else {
        # GNU's convolution alignment exactly as filter.c arranges — the
        # coefficient j multiplying x[t - j + 1 + off], the offset vanishing
        # for sides = 1 and centering the window at f %/% 2 for sides = 2.
        off <- if (sides == 1) 0L else f %/% 2
        out <- rep(NA_real_, n)
        for (i in 1:n) {
            acc <- 0
            ok <- TRUE
            for (j in 1:f) {
                idx <- i - j + 1 + off
                if (circular) {
                    idx <- (idx - 1) %% n + 1
                } else if (idx < 1 || idx > n) {
                    ok <- FALSE
                    break
                }
                if (is.na(x[idx])) {
                    ok <- FALSE
                    break
                }
                acc <- acc + filter[j] * x[idx]
            }
            if (ok) out[i] <- acc
        }
    }
    attr(out, "tsp") <- attr(x, "tsp")
    attr(out, "class") <- attr(x, "class")
    out
}

