## GNU's logistic distribution arrangements exactly — ported from
## nmath/plogis.c, nmath/qlogis.c, and nmath/dlogis.c with log1pexp /
## R_Log1_Exp tail stability and exact boundary/NaN warning semantics.
plogis <- function(q, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    n <- max(length(q), length(location), length(scale))
    if (length(q) == 0L || length(location) == 0L || length(scale) == 0L)
        return(numeric(0L))
    q <- rep_len(as.numeric(q), n)
    location <- rep_len(as.numeric(location), n)
    scale <- rep_len(as.numeric(scale), n)
    lower.tail <- isTRUE(as.logical(lower.tail)[1L])
    log.p <- isTRUE(as.logical(log.p)[1L])

    na_in <- is.na(q) | is.na(location) | is.na(scale)
    bad <- !na_in & (scale <= 0)
    z <- (q - location) / scale
    bad_z <- !na_in & !bad & is.nan(z)
    warn_nan <- any(bad | bad_z)

    out <- numeric(n)
    out[na_in] <- (q + location + scale)[na_in]
    out[bad | bad_z] <- NaN

    ok <- !na_in & !bad & !bad_z
    if (any(ok)) {
        zok <- z[ok]
        res <- numeric(length(zok))
        inf_neg <- zok == -Inf
        inf_pos <- zok == Inf
        fin <- !inf_neg & !inf_pos
        if (any(inf_neg)) {
            res[inf_neg] <- if (log.p) {
                if (lower.tail) -Inf else 0
            } else {
                if (lower.tail) 0 else 1
            }
        }
        if (any(inf_pos)) {
            res[inf_pos] <- if (log.p) {
                if (lower.tail) 0 else -Inf
            } else {
                if (lower.tail) 1 else 0
            }
        }
        if (any(fin)) {
            u <- if (lower.tail) -zok[fin] else zok[fin]
            if (log.p) {
                l1pe <- numeric(length(u))
                m1 <- u <= 18
                m3 <- u > 33.3
                m2 <- !m1 & !m3
                if (any(m1)) l1pe[m1] <- log1p(exp(u[m1]))
                if (any(m2)) l1pe[m2] <- u[m2] + exp(-u[m2])
                if (any(m3)) l1pe[m3] <- u[m3]
                res[fin] <- -l1pe
            } else {
                res[fin] <- 1 / (1 + exp(u))
            }
        }
        out[ok] <- res
    }
    if (warn_nan) warning("NaNs produced")
    out
}

qlogis <- function(p, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    n <- max(length(p), length(location), length(scale))
    if (length(p) == 0L || length(location) == 0L || length(scale) == 0L)
        return(numeric(0L))
    p <- rep_len(as.numeric(p), n)
    location <- rep_len(as.numeric(location), n)
    scale <- rep_len(as.numeric(scale), n)
    lower.tail <- isTRUE(as.logical(lower.tail)[1L])
    log.p <- isTRUE(as.logical(log.p)[1L])

    na_in <- is.na(p) | is.na(location) | is.na(scale)
    out <- numeric(n)
    out[na_in] <- (p + location + scale)[na_in]
    warn_nan <- FALSE

    ok <- !na_in
    if (any(ok)) {
        pok <- p[ok]
        lok <- location[ok]
        sok <- scale[ok]
        res <- numeric(length(pok))
        if (log.p) {
            bad_p <- pok > 0
            at_0 <- pok == -Inf
            at_1 <- pok == 0
        } else {
            bad_p <- pok < 0 | pok > 1
            at_0 <- pok == 0
            at_1 <- pok == 1
        }
        bad_s <- !bad_p & !at_0 & !at_1 & (sok < 0)
        zero_s <- !bad_p & !at_0 & !at_1 & (sok == 0)
        mid <- !bad_p & !at_0 & !at_1 & !bad_s & !zero_s

        if (any(bad_p | bad_s)) {
            res[bad_p | bad_s] <- NaN
            warn_nan <- TRUE
        }
        if (any(at_0)) res[at_0] <- if (lower.tail) -Inf else Inf
        if (any(at_1)) res[at_1] <- if (lower.tail) Inf else -Inf
        if (any(zero_s)) res[zero_s] <- lok[zero_s]
        if (any(mid)) {
            pm <- pok[mid]
            if (log.p) {
                ## R_Log1_Exp(pm) = log(1 - exp(pm))
                l1e <- numeric(length(pm))
                hi <- pm > -log(2)
                if (any(hi)) l1e[hi] <- log(-expm1(pm[hi]))
                if (any(!hi)) l1e[!hi] <- log1p(-exp(pm[!hi]))
                qval <- if (lower.tail) pm - l1e else l1e - pm
            } else {
                qval <- log(if (lower.tail) pm / (1 - pm) else (1 - pm) / pm)
            }
            res[mid] <- lok[mid] + sok[mid] * qval
        }
        out[ok] <- res
    }
    if (warn_nan) warning("NaNs produced")
    out
}

dlogis <- function(x, location = 0, scale = 1, log = FALSE) {
    n <- max(length(x), length(location), length(scale))
    if (length(x) == 0L || length(location) == 0L || length(scale) == 0L)
        return(numeric(0L))
    x <- rep_len(as.numeric(x), n)
    location <- rep_len(as.numeric(location), n)
    scale <- rep_len(as.numeric(scale), n)
    log <- isTRUE(as.logical(log)[1L])

    na_in <- is.na(x) | is.na(location) | is.na(scale)
    bad <- !na_in & (scale <= 0)
    out <- numeric(n)
    out[na_in] <- (x + location + scale)[na_in]
    out[bad] <- NaN
    ok <- !na_in & !bad
    if (any(ok)) {
        z <- abs((x[ok] - location[ok]) / scale[ok])
        e <- exp(-z)
        f <- 1 + e
        out[ok] <- if (log) -(z + log(scale[ok] * f * f)) else e / (scale[ok] * f * f)
    }
    if (any(bad)) warning("NaNs produced")
    out
}

