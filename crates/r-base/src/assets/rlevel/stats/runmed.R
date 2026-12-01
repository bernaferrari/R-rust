# GNU's smoothEnds exactly — Tukey's end-point rule exactly as the
# arrangement arranges.
smoothEnds <- function(y, k = 3) {
    med3 <- function(a, b, c) {
        m <- b
        if (a < b) {
            if (c < b) m <- if (a >= c) a else c
        } else {
            if (c > b) m <- if (a <= c) a else c
        }
        m
    }
    med3i <- function(a, b, c) {
        med3(a, b, c)
    }
    med.3 <- function(x) med3(x[[1]], x[[2]], x[[3]])
    med.odd <- function(x, n) {
        half <- (n + 1) %/% 2
        sort(x, partial = half)[half]
    }
    k <- as.integer(k)
    k <- k %/% 2
    if (k < 1) return(y)
    n <- length(y)
    n_1 <- n - 1
    n_2 <- n - 2
    sm <- y
    if (k >= 2) {
        sm[2] <- med.3(y[1:3])
        sm[n_1] <- med.3(y[c(n, n_1, n_2)])
        if (k >= 3) {
            for (i in 3:k) {
                j <- 2 * i - 1
                sm[i] <- med.odd(y[1:j], j)
                sm[n - i + 1] <- med.odd(y[(n + 1 - j):n], j)
            }
        }
    }
    sm[1] <- med3i(y[1], sm[2], sm[2] - 2 * (sm[3] - sm[2]))
    sm[n] <- med3i(y[n], sm[n_1], sm[n_1] - 2 * (sm[n_2] - sm[n_1]))
    sm
}


