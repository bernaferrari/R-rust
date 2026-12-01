# GNU's pairwise.table exactly as the lower-triangular lattice arranges:
# rows i-1 against columns j with the adjusted values filling column-major.
pairwise.table <- function(compare.levels, level.names, p.adjust.method) {
    k <- length(level.names)
    nr <- k - 1
    vals <- rep(NA_real_, nr * nr)
    raw <- c()
    positions <- c()
    for (i in 2:k) {
        for (j in 1:(i - 1)) {
            v <- compare.levels(i, j)
            # column-major position: row i-1, column j of the nr x nr matrix
            positions <- c(positions, (j - 1) * nr + (i - 1))
            raw <- c(raw, v)
        }
    }
    adj <- p.adjust(raw, p.adjust.method)
    vals[positions] <- adj
    matrix(vals, nr, nr)
}

# GNU's pairwise.t.test exactly — the pooled-SD lattice over tapply.
pairwise.t.test <- function(x, g, p.adjust.method = p.adjust.methods, pool.sd = !paired,
                            paired = FALSE, alternative = c("two.sided", "less", "greater"), ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    g <- factor(g)
    METHOD <- "t tests with pooled SD"
    xbar <- tapply(x, g, mean, na.rm = TRUE)
    sdv <- tapply(x, g, sd, na.rm = TRUE)
    n <- tapply(!is.na(x), g, sum)
    degf <- n - 1
    total.degf <- sum(degf)
    pooled.sd <- sqrt(sum(ifelse(degf > 0, sdv^2, 0) * degf) / total.degf)
    compare.levels <- function(i, j) {
        dif <- xbar[i] - xbar[j]
        se.dif <- pooled.sd * sqrt(1 / n[i] + 1 / n[j])
        t.val <- dif / se.dif
        if (alternative == "two.sided")
            2 * pt(-abs(t.val), total.degf)
        else
            pt(t.val, total.degf, lower.tail = (alternative == "less"))
    }
    PVAL <- pairwise.table(compare.levels, levels(g), p.adjust.method)
    structure(list(method = METHOD, p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

# GNU's pairwise.wilcox.test exactly as the delegation arranges.
pairwise.wilcox.test <- function(x, g, p.adjust.method = p.adjust.methods, paired = FALSE, ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    g <- factor(g)
    compare.levels <- function(i, j) {
        xi <- x[as.integer(g) == i]
        xj <- x[as.integer(g) == j]
        wilcox.test(xi, xj, paired = paired, ...)$p.value
    }
    PVAL <- pairwise.table(compare.levels, levels(g), p.adjust.method)
    structure(list(method = "Wilcoxon rank sum test with continuity correction",
                   p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

# GNU's pairwise.prop.test exactly as the delegation arranges.
pairwise.prop.test <- function(x, n, p.adjust.method = p.adjust.methods, ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    compare.levels <- function(i, j) {
        prop.test(x[c(i, j)], n[c(i, j)], ...)$p.value
    }
    level.names <- if (is.null(names(x))) seq_along(x) else names(x)
    PVAL <- pairwise.table(compare.levels, level.names, p.adjust.method)
    structure(list(method = "Pairwise comparison of proportions",
                   p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

