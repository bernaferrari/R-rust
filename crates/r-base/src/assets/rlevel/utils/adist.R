# GNU's adist exactly as the Levenshtein dynamic program arranges — unit
# insertion, deletion and substitution costs across the matrix of pairs.
adist <- function(x, y = NULL, costs = NULL, counts = FALSE, fixed = TRUE,
                  partial = !fixed, ignore.case = FALSE, useBytes = FALSE) {
    if (is.null(y)) y <- x
    c_ins <- 1; c_del <- 1; c_sub <- 1
    if (!is.null(costs)) {
        if (is.list(costs)) costs <- unlist(costs)
        nms <- names(costs)
        if (!is.null(nms)) {
            if ("insertions" %in% nms || "ins" %in% nms) c_ins <- costs[match(c("insertions", "ins"), nms, nomatch = 0L)[1L]]
            if ("deletions" %in% nms || "del" %in% nms) c_del <- costs[match(c("deletions", "del"), nms, nomatch = 0L)[1L]]
            if ("substitutions" %in% nms || "sub" %in% nms) c_sub <- costs[match(c("substitutions", "sub"), nms, nomatch = 0L)[1L]]
        }
    }
    dist_one <- function(a, b) {
        if (is.na(a) || is.na(b)) {
            return(list(dist = NA_real_, ins = NA_integer_, del = NA_integer_, sub = NA_integer_, trafo = NA_character_))
        }
        if (ignore.case) {
            a <- tolower(a); b <- tolower(b)
        }
        ca <- strsplit(a, "", fixed = TRUE)[[1]]
        cb <- strsplit(b, "", fixed = TRUE)[[1]]
        n <- length(ca); m <- length(cb)
        d <- matrix(0, n + 1, m + 1)
        for (i in 0:n) d[i + 1, 1] <- i * c_del
        for (j in 0:m) d[1, j + 1] <- j * c_ins
        if (n > 0 && m > 0) {
            for (i in 1:n) {
                for (j in 1:m) {
                    cost <- if (ca[i] == cb[j]) 0 else c_sub
                    d[i + 1, j + 1] <- min(
                        d[i, j + 1] + c_del,
                        d[i + 1, j] + c_ins,
                        d[i, j] + cost
                    )
                }
            }
        }
        dist <- d[n + 1, m + 1]
        if (!counts) return(list(dist = dist))
        i <- n; j <- m
        ops <- character()
        n_ins <- 0L; n_del <- 0L; n_sub <- 0L
        while (i > 0 || j > 0) {
            if (i > 0 && j > 0 && d[i + 1, j + 1] == d[i, j] + (if (ca[i] == cb[j]) 0 else c_sub)) {
                if (ca[i] == cb[j]) {
                    ops <- c("M", ops)
                } else {
                    ops <- c("S", ops)
                    n_sub <- n_sub + 1L
                }
                i <- i - 1L; j <- j - 1L
            } else if (i > 0 && d[i + 1, j + 1] == d[i, j + 1] + c_del) {
                ops <- c("D", ops)
                n_del <- n_del + 1L
                i <- i - 1L
            } else {
                ops <- c("I", ops)
                n_ins <- n_ins + 1L
                j <- j - 1L
            }
        }
        list(dist = dist, ins = n_ins, del = n_del, sub = n_sub, trafo = paste(ops, collapse = ""))
    }
    nx <- length(x); ny <- length(y)
    out <- matrix(0, nx, ny)
    if (counts) {
        cnt <- array(0L, dim = c(nx, ny, 3L), dimnames = list(NULL, NULL, c("ins", "del", "sub")))
        tr <- matrix("", nx, ny)
    }
    for (i in seq_len(nx)) {
        for (j in seq_len(ny)) {
            r <- dist_one(x[i], y[j])
            out[i, j] <- r$dist
            if (counts) {
                cnt[i, j, 1L] <- r$ins
                cnt[i, j, 2L] <- r$del
                cnt[i, j, 3L] <- r$sub
                tr[i, j] <- r$trafo
            }
        }
    }
    if (counts) {
        attr(out, "counts") <- cnt
        attr(out, "trafos") <- tr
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


