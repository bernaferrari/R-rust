# GNU's oneway.test exactly — the classic ANOVA F for equal variances and
# Welch's weighted statistic with the correction lattice for unequal.
oneway.test <- function(x, ...) UseMethod("oneway.test")
oneway.test.formula <- function(formula, data, subset, na.action, var.equal = FALSE, ...) {
    fenv <- attr(formula, ".Environment")
    y <- eval(formula[[2]], fenv)
    g <- factor(eval(formula[[3]], fenv))
    k <- length(unique(g))
    n.i <- tapply(y, g, length)
    m.i <- tapply(y, g, mean)
    v.i <- tapply(y, g, var)
    w.i <- n.i / v.i
    sum.w.i <- sum(w.i)
    tmp <- sum((1 - w.i / sum.w.i)^2 / (n.i - 1)) / (k^2 - 1)
    METHOD <- "One-way analysis of means"
    if (var.equal) {
        n <- sum(n.i)
        STATISTIC <- ((sum(n.i * (m.i - mean(y))^2) / (k - 1)) /
                      (sum((n.i - 1) * v.i) / (n - k)))
        PARAMETER <- c(k - 1, n - k)
        PVAL <- pf(STATISTIC, k - 1, n - k, lower.tail = FALSE)
    } else {
        m <- sum(w.i * m.i) / sum.w.i
        STATISTIC <- sum(w.i * (m.i - m)^2) /
            ((k - 1) * (1 + 2 * (k - 2) * tmp))
        PARAMETER <- c(k - 1, 1 / (3 * tmp))
        PVAL <- pf(STATISTIC, k - 1, 1 / (3 * tmp), lower.tail = FALSE)
        METHOD <- paste(METHOD, "(not assuming equal variances)")
    }
    structure(list(statistic = structure(STATISTIC, names = "F"),
                   parameter = structure(PARAMETER, names = c("num df", "denom df")),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}


