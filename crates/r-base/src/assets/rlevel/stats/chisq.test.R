# GNU's chisq.test lattice — Pearson's statistic over observed and
# expected frequencies, including the two-sample contingency-table branch.
# The simulated-p-value machinery remains outside this port's native
# runtime surface; the exact asymptotic branches are GNU's arithmetic.
chisq.test <- function(x, y = NULL, correct = TRUE, p = rep(1/length(x), length(x)),
                       rescale.p = FALSE, simulate.p.value = FALSE, B = 2000) {
    DNAME <- deparse(substitute(x))
    if (is.data.frame(x))
        x <- as.matrix(x)
    if (is.matrix(x) && min(dim(x)) == 1L)
        x <- as.vector(x)
    if (!is.matrix(x) && !is.null(y)) {
        if (length(x) != length(y))
            stop("'x' and 'y' must have the same length")
        DNAME2 <- deparse(substitute(y))
        xname <- if(length(DNAME) > 1L || nchar(DNAME) > 30) "" else DNAME
        yname <- if(length(DNAME2) > 1L || nchar(DNAME2) > 30) "" else DNAME2
        OK <- complete.cases(x, y)
        x <- factor(x[OK])
        y <- factor(y[OK])
        if ((nlevels(x) < 2L) || (nlevels(y) < 2L))
            stop("'x' and 'y' must have at least 2 levels")
        x <- table(x, y)
        names(dimnames(x)) <- c(xname, yname)
        DNAME <- paste(paste(DNAME, collapse = "\n"), "and",
                       paste(DNAME2, collapse = "\n"))
    }

    if (any(x < 0) || anyNA(x))
        stop("all entries of 'x' must be nonnegative and finite")
    if ((n <- sum(x)) == 0)
        stop("at least one entry of 'x' must be positive")

    almost.1 <- 1 - 64 * .Machine$double.eps
    if (is.matrix(x)) {
        METHOD <- "Pearson's Chi-squared test"
        nr <- as.integer(nrow(x))
        nc <- as.integer(ncol(x))
        if (is.na(nr) || is.na(nc) || is.na(nr * nc))
            stop("invalid nrow(x) or ncol(x)", domain = NA)
        sr <- rowSums(x)
        sc <- colSums(x)
        E <- outer(sr, sc) / n
        v <- function(r, c, n) c * r * (n - r) * (n - c)/n^3
        V <- outer(sr, sc, v, n)
        dimnames(E) <- dimnames(x)
        if (simulate.p.value && all(sr > 0) && all(sc > 0)) {
            setMETH <- function()
                METHOD <<- paste(METHOD, "with simulated p-value\n\t (based on",
                                 B, "replicates)")
            if (!is.numeric(B) || length(B) != 1L || is.na(B) || B < 1)
                stop("'B' must be a positive integer")
            B <- as.integer(B)
            STATISTIC <- sum((x - E)^2 / E)
            PARAMETER <- NA
            if (any(x != round(x)))
                warning("non-integer counts in simulated chi-squared test")
            tables <- r2dtable(B, as.integer(round(sr)), as.integer(round(sc)))
            sims <- vapply(tables, function(m) sum((m - E)^2 / E), numeric(1L))
            PVAL <- (1 + sum(sims >= almost.1 * STATISTIC)) / (B + 1)
            setMETH()
        } else {
            if (simulate.p.value)
                warning("cannot compute simulated p-value with zero marginals")
            if (correct && nrow(x) == 2L && ncol(x) == 2L) {
                YATES <- min(0.5, abs(x-E))
                if (YATES > 0)
                    METHOD <- paste(METHOD, "with Yates' continuity correction")
            } else {
                YATES <- 0
            }
            STATISTIC <- sum((abs(x - E) - YATES)^2 / E)
            PARAMETER <- (nr - 1L) * (nc - 1L)
            PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
        }
    } else {
        if(length(dim(x)) > 2L)
            stop("invalid 'x'")
        if (length(x) == 1L)
            stop("'x' must at least have 2 elements")
        if (length(x) != length(p))
            stop("'x' and 'p' must have the same number of elements")
        if(any(p < 0)) stop("probabilities must be non-negative.")
        if(abs(sum(p)-1) > sqrt(.Machine$double.eps)) {
            if(rescale.p) p <- p/sum(p)
            else stop("probabilities must sum to 1.")
        }
        METHOD <- "Chi-squared test for given probabilities"
        E <- n * p
        V <- n * p * (1 - p)
        STATISTIC <- sum((x - E) ^ 2 / E)
        names(E) <- names(x)
        if (simulate.p.value) {
            if (!is.numeric(B) || length(B) != 1L || is.na(B) || B < 1)
                stop("'B' must be a positive integer")
            B <- as.integer(B)
            METHOD <- paste(METHOD, "with simulated p-value\n\t (based on",
                            B, "replicates)")
            PARAMETER <- NA
            nx <- length(x)
            sm <- rmultinom(B, as.integer(round(n)), p)
            ss <- colSums((sm - E)^2 / E)
            PVAL <- (1 + sum(ss >= almost.1 * STATISTIC)) / (B + 1)
        } else {
            PARAMETER <- length(x) - 1
            PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
        }
    }

    names(STATISTIC) <- "X-squared"
    names(PARAMETER) <- "df"
    if (any(E < 5) && is.finite(PARAMETER))
        warning("Chi-squared approximation may be incorrect")

    structure(list(statistic = STATISTIC,
                   parameter = PARAMETER,
                   p.value = PVAL,
                   method = METHOD,
                   data.name = DNAME,
                   observed = x,
                   expected = E,
                   residuals = (x - E) / sqrt(E),
                   stdres = (x - E) / sqrt(V)),
              class = "htest")
}
