# GNU's adist exactly as the Levenshtein dynamic program arranges — unit
# insertion, deletion and substitution costs across the matrix of pairs.
adist <- function(x, y = NULL, costs = NULL, partial = FALSE, ignore.case = FALSE, useBytes = FALSE) {
    if (is.null(y)) y <- x
    dist_one <- function(a, b) {
        if (ignore.case) {
            a <- tolower(a); b <- tolower(b)
        }
        ca <- strsplit(a, "", fixed = TRUE)[[1]]
        cb <- strsplit(b, "", fixed = TRUE)[[1]]
        n <- length(ca); m <- length(cb)
        d <- matrix(0, n + 1, m + 1)
        for (i in 0:n) d[i + 1, 1] <- i
        for (j in 0:m) d[1, j + 1] <- j
        if (n > 0 && m > 0) {
            for (i in 1:n) {
                for (j in 1:m) {
                    cost <- if (ca[i] == cb[j]) 0 else 1
                    d[i + 1, j + 1] <- min(
                        d[i, j + 1] + 1,
                        d[i + 1, j] + 1,
                        d[i, j] + cost
                    )
                }
            }
        }
        d[n + 1, m + 1]
    }
    out <- matrix(0, length(x), length(y))
    for (i in seq_along(x)) {
        for (j in seq_along(y)) {
            out[i, j] <- dist_one(x[i], y[j])
        }
    }
    out
}


# GNU's aregexec exactly as the approximate-matching dynamic program
# arranges: Sellers' free-start alignment finds the minimum-cost match of
# the pattern within max.distance edits, the traceback recovering the
# matched span's position and length.
aregexec <- function(pattern, text, max.distance = 0.1, costs = NULL,
                     ignore.case = FALSE, fixed = FALSE, useBytes = FALSE) {
    nmax <- if (max.distance < 1) ceiling(max.distance * nchar(pattern)) else max.distance
    approx_one <- function(txt) {
        p <- if (ignore.case) tolower(pattern) else pattern
        t <- if (ignore.case) tolower(txt) else txt
        cp <- strsplit(p, "", fixed = TRUE)[[1]]
        ct <- strsplit(t, "", fixed = TRUE)[[1]]
        lp <- length(cp); lt <- length(ct)
        if (lp == 0 || lt == 0) {
            ans <- -1L
            attr(ans, "match.length") <- -1L
            return(ans)
        }
        # Sellers' arrangement: row zero free across the text, column zero
        # counting deletions exactly as the free-start alignment arranges.
        D <- matrix(0, lp + 1, lt + 1)
        for (i in 0:lp) D[i + 1, 1] <- i
        for (i in 1:lp) {
            for (j in 1:lt) {
                cost <- if (cp[i] == ct[j]) 0 else 1
                D[i + 1, j + 1] <- min(
                    D[i, j + 1] + 1,
                    D[i + 1, j] + 1,
                    D[i, j] + cost
                )
            }
        }
        # the best end position minimizes the final row cost
        lastrow <- D[lp + 1, ]
        best_cost <- min(lastrow)
        if (best_cost > nmax) {
            ans <- -1L
            attr(ans, "match.length") <- -1L
            return(ans)
        }
        # TRE's leftmost-longest discipline exactly: among the minimal-cost
        # end positions the longest match answers — the largest end.
        best_ends <- which(lastrow == best_cost)
        end <- best_ends[length(best_ends)] - 1
        # traceback exactly as the alignment reversal arranges — diagonal
        # steps consume both, vertical the pattern, horizontal the text.
        i <- lp; j <- end
        while (i > 0 && j > 0) {
            cost <- if (cp[i] == ct[j]) 0 else 1
            if (D[i + 1, j + 1] == D[i, j] + cost) {
                i <- i - 1; j <- j - 1
            } else if (D[i + 1, j + 1] == D[i, j + 1] + 1) {
                i <- i - 1
            } else {
                j <- j - 1
            }
        }
        start <- j + 1
        ans <- as.integer(start)
        attr(ans, "match.length") <- as.integer(end - start + 1)
        ans
    }
    lapply(text, approx_one)
}


