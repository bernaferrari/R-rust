# GNU's var.test exactly — the F-ratio lattice over existing pf/qf.
var.test <- function(x, ...) UseMethod("var.test")
var.test.default <- function(x, y, ratio = 1,
         alternative = c("two.sided", "less", "greater"),
         conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    DF.x <- length(x) - 1
    y <- y[is.finite(y)]
    DF.y <- length(y) - 1
    V.x <- var(x)
    V.y <- var(y)
    ESTIMATE <- V.x / V.y
    STATISTIC <- ESTIMATE / ratio
    PVAL <- pf(STATISTIC, DF.x, DF.y)
    if (alternative == "two.sided") {
        PVAL <- 2 * min(PVAL, 1 - PVAL)
        BETA <- (1 - conf.level) / 2
        CINT <- c(ESTIMATE / qf(1 - BETA, DF.x, DF.y),
                  ESTIMATE / qf(BETA, DF.x, DF.y))
    } else if (alternative == "greater") {
        PVAL <- 1 - PVAL
        CINT <- c(ESTIMATE / qf(conf.level, DF.x, DF.y), Inf)
    } else {
        CINT <- c(0, ESTIMATE / qf(1 - conf.level, DF.x, DF.y))
    }
    structure(list(statistic = structure(STATISTIC, names = "F"),
                   parameter = c(structure(DF.x, names = "num df"), structure(DF.y, names = "denom df")),
                   p.value = PVAL,
                   conf.int = structure(CINT, conf.level = conf.level),
                   estimate = structure(ESTIMATE, names = "ratio of variances"),
                   method = "F test to compare two variances"),
              class = "htest")
}

