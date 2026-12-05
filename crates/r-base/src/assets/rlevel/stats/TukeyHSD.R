# GNU's TukeyHSD exactly — the pairwise studentized range arrangement
# over model-frame means. This covers the aov lattice the regression
# corpus exercises: complete cases ride the model frame, empty factor
# cells disappear, and ordered=TRUE sorts the surviving means.
TukeyHSD <- function(x, which, ordered = FALSE, conf.level = 0.95, ...) {
    if (is.null(x$model)) stop("no model frame in the fitted model")
    if (missing(which)) which <- names(x$model)[[2L]]
    y <- x$model[[1L]]
    g <- x$model[[which]]
    keep <- !is.na(y) & !is.na(g)
    y <- y[keep]
    g <- factor(g[keep])
    lv <- levels(g)
    ng <- length(lv)
    means <- numeric(ng)
    counts <- numeric(ng)
    for (li in seq_len(ng)) {
        vals <- y[as.integer(g) == li]
        counts[li] <- length(vals)
        means[li] <- sum(vals) / length(vals)
    }
    nonempty <- counts > 0
    lv <- lv[nonempty]
    means <- means[nonempty]
    counts <- counts[nonempty]
    if (as.logical(ordered)) {
        ord <- order(means)
        lv <- lv[ord]
        means <- means[ord]
        counts <- counts[ord]
    }
    ng <- length(means)
    est <- numeric(0)
    sev <- numeric(0)
    pn <- character(0)
    if (ng > 1L) {
        for (a in 1L:(ng - 1L)) {
            for (b in (a + 1L):ng) {
                est <- c(est, means[b] - means[a])
                sev <- c(sev, sqrt((sum(x$residuals^2) / x$df.residual) / 2 * (1 / counts[a] + 1 / counts[b])))
                pn <- c(pn, paste0(lv[b], "-", lv[a]))
            }
        }
    }
    qq <- qtukey(conf.level, ng, x$df.residual)
    out <- matrix(0, length(est), 4L)
    for (i in seq_along(est)) {
        hw <- qq * sev[i]
        out[i, 1L] <- est[i]
        out[i, 2L] <- est[i] - hw
        out[i, 3L] <- est[i] + hw
        out[i, 4L] <- ptukey(abs(est[i]) / sev[i], ng, x$df.residual, lower.tail = FALSE)
    }
    rownames(out) <- pn
    colnames(out) <- c("diff", "lwr", "upr", "p adj")
    ans <- list(out)
    names(ans) <- which
    structure(ans, class = c("TukeyHSD", "multicomp"), orig.call = x$call,
              conf.level = conf.level, ordered = ordered)
}

print.TukeyHSD <- function(x, digits = getOption("digits"), ...)
{
    cat("  Tukey multiple comparisons of means\n")
    cat("    ", format(100*attr(x, "conf.level"), 2),
        "% family-wise confidence level\n", sep = "")
    if (attr(x, "ordered"))
        cat("    factor levels have been ordered\n")
    cat("\nFit: ", deparse(attr(x, "orig.call"), 500L), "\n\n", sep = "")
    xx <- unclass(x)
    attr(xx, "orig.call") <- attr(xx, "conf.level") <- attr(xx, "ordered") <- NULL
    xx[] <- lapply(xx, function(z, digits)
               {z[, "p adj"] <- round(z[, "p adj"], digits); z},
                   digits = digits)
    print.default(xx, digits, ...)
    invisible(x)
}
