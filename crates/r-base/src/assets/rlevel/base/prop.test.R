# GNU's prop.test exactly — the full k-sample lattice with the Yates
# correction folding against the deviation magnitudes.
prop.test <- function(x, n, p = NULL, alternative = c("two.sided", "less", "greater"),
                      conf.level = 0.95, correct = TRUE) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (is.null(p) && length(x) == 1) p <- 0.5
    k <- length(x)
    ESTIMATE <- x / n
    CINT <- NULL
    YATES <- if (correct && k <= 2) 0.5 else 0
    if (k == 1) {
        z <- qnorm(if (alternative == "two.sided") (1 + conf.level) / 2 else conf.level)
        YATES <- min(YATES, abs(x - n * p))
        z22n <- z^2 / (2 * n)
        p.c <- ESTIMATE + YATES / n
        p.u <- if (p.c >= 1) 1 else (p.c + z22n + z * sqrt(p.c * (1 - p.c) / n + z22n / (2 * n))) / (1 + 2 * z22n)
        p.c <- ESTIMATE - YATES / n
        p.l <- if (p.c <= 0) 0 else (p.c + z22n - z * sqrt(p.c * (1 - p.c) / n + z22n / (2 * n))) / (1 + 2 * z22n)
        CINT <- switch(alternative,
            "two.sided" = c(max(p.l, 0), min(p.u, 1)),
            "greater" = c(max(p.l, 0), 1),
            "less" = c(0, min(p.u, 1)))
    } else if ((k == 2) && is.null(p)) {
        DELTA <- ESTIMATE[1] - ESTIMATE[2]
        YATES <- min(YATES, abs(DELTA) / sum(1 / n))
        WIDTH <- (switch(alternative,
            "two.sided" = qnorm((1 + conf.level) / 2),
            qnorm(conf.level))
            * sqrt(sum(ESTIMATE * (1 - ESTIMATE) / n))
            + YATES * sum(1 / n))
        CINT <- switch(alternative,
            "two.sided" = c(max(DELTA - WIDTH, -1), min(DELTA + WIDTH, 1)),
            "greater" = c(max(DELTA - WIDTH, -1), 1),
            "less" = c(-1, min(DELTA + WIDTH, 1)))
    }
    METHOD <- paste(if (k == 1) "1-sample proportions test" else
                    paste0(k, "-sample test for ",
                           if (is.null(p)) "equality of" else "given",
                           " proportions"),
                    if (YATES) "with" else "without",
                    "continuity correction")
    if (is.null(p)) {
        p <- sum(x) / sum(n)
        PARAMETER <- k - 1
    } else {
        PARAMETER <- k
    }
    x <- cbind(x, n - x)
    E <- cbind(n * p, n * (1 - p))
    STATISTIC <- sum((abs(x - E) - YATES)^2 / E)
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = as.numeric(PVAL),
                   conf.int = if (is.null(CINT)) NULL else structure(CINT, conf.level = conf.level),
                   estimate = ESTIMATE,
                   method = METHOD),
              class = "htest")
}

