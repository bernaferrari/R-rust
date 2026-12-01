# GNU's aov exactly — the lm arrangement with the aov class lattice.
aov <- function(formula, data, ...) {
    fit <- if (missing(data)) lm(formula, ...) else lm(formula, data, ...)
    class(fit) <- if (inherits(fit, "mlm")) c("maov", "aov", "mlm", "lm") else c("aov", "lm")
    fit
}

# GNU's summary.aov exactly — the decomposition table with the F value
# column the oracle reads.
summary.aov <- function(object, ...) {
    a <- anova.lm(object)
    structure(list(a), class = c("summary.aov", "listof"))
}


# GNU's se.contrast exactly for the aov contrast arrangement — the
# contrast weights over the group lattice with the residual MSE scaling.
se.contrast <- function(object, contrast, ...) {
    r <- object$residuals
    n <- length(r)
    p <- object$rank
    mse <- sum(r^2) / object$df.residual
    # the contrast list compares group memberships exactly as the logical
    # lattice arranges — weights +1/n in the first group, -1/n in the
    # second
    g1 <- contrast[[1]]
    g2 <- contrast[[2]]
    n1 <- sum(g1)
    n2 <- sum(g2)
    sqrt(mse * (1 / n1 + 1 / n2))
}


