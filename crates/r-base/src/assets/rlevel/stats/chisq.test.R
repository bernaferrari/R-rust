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
    if (simulate.p.value)
        stop("simulated p-values are not supported in this port")

    if (is.matrix(x)) {
        METHOD <- "Pearson's Chi-squared test"
        nr <- as.integer(nrow(x))
        nc <- as.integer(ncol(x))
        sr <- rowSums(x)
        sc <- colSums(x)
        E <- outer(sr, sc) / n
        v <- function(r, c, n) c * r * (n - r) * (n - c)/n^3
        V <- outer(sr, sc, v, n)
        dimnames(E) <- dimnames(x)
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
        PARAMETER <- length(x) - 1
        PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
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
