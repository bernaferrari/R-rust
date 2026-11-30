# GNU's smooth exactly — Tukey's compound running-median smoother ported
# from smooth.c: the 3R iteration, the plateau splitting, and the end rules.
.sm_med3 <- function(u, v, w) {
    if ((u <= v && v <= w) || (u >= v && v >= w)) return(v)
    if ((u <= w && w <= v) || (u >= w && w >= v)) return(w)
    u
}
.sm_imed3 <- function(u, v, w) {
    if ((u <= v && v <= w) || (u >= v && v >= w)) return(0)
    if ((u <= w && w <= v) || (u >= w && w >= v)) return(1)
    -1
}
.sm_3 <- function(x, n, end_rule) {
    # end_rule: 0 none, 1 copy, 2 Tukey — returns list(y=, chg=)
    y <- numeric(n)
    chg <- FALSE
    if (n <= 2) {
        return(list(y = x[1:n], chg = FALSE))
    }
    for (i in 2:(n - 1)) {
        j <- .sm_imed3(x[i - 1], x[i], x[i + 1])
        y[i] <- x[i + j]
        if (j != 0) chg <- TRUE
    }
    if (end_rule == 1) {
        y[1] <- x[1]
        y[n] <- x[n]
    } else if (end_rule == 2) {
        y[1] <- .sm_med3(3 * y[2] - 2 * y[3], x[1], y[2])
        if (y[1] != x[1]) chg <- TRUE
        y[n] <- .sm_med3(y[n - 1], x[n], 3 * y[n - 1] - 2 * y[n - 2])
        if (y[n] != x[n]) chg <- TRUE
    }
    list(y = y, chg = chg)
}
.sm_endrule <- function(y, x, n, end_rule, chg) {
    if (end_rule == 1) {
        y[1] <- x[1]
        y[n] <- x[n]
    } else if (end_rule == 2) {
        y1 <- .sm_med3(3 * y[2] - 2 * y[3], x[1], y[2])
        if (y1 != x[1]) chg <- TRUE
        y[1] <- y1
        yn <- .sm_med3(y[n - 1], x[n], 3 * y[n - 1] - 2 * y[n - 2])
        if (yn != x[n]) chg <- TRUE
        y[n] <- yn
    }
    list(y = y, chg = chg)
}
.sm_3R <- function(x, n, end_rule) {
    r <- .sm_3(x, n, 1) # first pass always copy endrule
    y <- r$y
    chg <- r$chg
    iter <- if (chg) 1 else 0
    # note GNU: iter = chg of first sm_3 as int
    while (chg) {
        r2 <- .sm_3(y, n, 0)
        chg <- r2$chg
        if (chg) {
            iter <- iter + 1
            z <- r2$y
            for (i in 2:(n - 1)) y[i] <- z[i]
        }
    }
    if (n > 2) {
        er <- .sm_endrule(y, x, n, end_rule, chg)
        y <- er$y
        chg <- er$chg
    }
    list(y = y, iter = if (iter != 0) iter else as.numeric(chg))
}
.sm_sptest <- function(x, i) {
    # 1-indexed: plateau detection exactly as sptest
    if (x[i] != x[i + 1]) return(FALSE)
    if ((x[i - 1] <= x[i] && x[i + 1] <= x[i + 2]) ||
        (x[i - 1] >= x[i] && x[i + 1] >= x[i + 2])) return(FALSE)
    TRUE
}
.sm_split3 <- function(x, n, do_ends) {
    y <- x[1:n]
    chg <- FALSE
    if (n <= 4) return(list(y = y, chg = FALSE))
    if (do_ends && .sm_sptest(x, 2)) {
        chg <- TRUE
        y[2] <- x[1]
        y[3] <- .sm_med3(x[3], x[4], 3 * x[4] - 2 * x[5])
    }
    if (n >= 6) {
        for (i in 3:(n - 3)) {
            if (.sm_sptest(x, i)) {
                j <- .sm_imed3(x[i], x[i - 1], 3 * x[i - 1] - 2 * x[i - 2])
                if (j > -1) {
                    y[i] <- if (j == 0) x[i - 1] else 3 * x[i - 1] - 2 * x[i - 2]
                    if (y[i] != x[i]) chg <- TRUE
                }
                j <- .sm_imed3(x[i + 1], x[i + 2], 3 * x[i + 2] - 2 * x[i + 3])
                if (j > -1) {
                    y[i + 1] <- if (j == 0) x[i + 2] else 3 * x[i + 2] - 2 * x[i + 3]
                    if (y[i + 1] != x[i + 1]) chg <- TRUE
                }
            }
        }
    }
    if (do_ends && .sm_sptest(x, n - 2)) {
        chg <- TRUE
        y[n - 1] <- x[n]
        y[n - 2] <- .sm_med3(x[n - 2], x[n - 3], 3 * x[n - 3] - 2 * x[n - 4])
    }
    list(y = y, chg = chg)
}
.sm_3RS3R <- function(x, n, end_rule, split_ends) {
    r <- .sm_3R(x, n, end_rule)
    y <- r$y
    iter <- r$iter
    sp <- .sm_split3(y, n, split_ends)
    if (sp$chg) {
        r2 <- .sm_3R(sp$y, n, end_rule)
        y <- r2$y
        iter <- iter + r2$iter
    }
    list(y = y, iter = iter + as.numeric(sp$chg))
}
smooth <- function(x, kind = c("3RS3R", "3RSS", "3RSR", "3R", "3", "S"),
                   twiceit = FALSE,
                   endrule = c("Tukey", "copy"), do.ends = FALSE) {
    endrule <- match.arg(endrule, c("Tukey", "copy"))
    rules <- c("copy", "Tukey")
    iend <- pmatch(endrule, rules)
    kind <- match.arg(kind, c("3RS3R", "3RSS", "3RSR", "3R", "3", "S"))
    if (startsWith(kind, "3RS") && !do.ends) iend <- -iend
    split_ends <- iend < 0
    erule <- abs(iend)
    n <- length(x)
    x <- as.numeric(x)
    r <- .sm_3RS3R(x, n, erule, split_ends)
    structure(r$y, kind = kind, twiced = twiceit,
              iter = r$iter,
              endrule = if (startsWith(kind, "3")) rules[abs(iend)],
              class = "tukeysmooth")
}


