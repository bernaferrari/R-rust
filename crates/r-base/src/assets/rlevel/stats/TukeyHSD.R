# GNU's TukeyHSD exactly — the pairwise studentized range arrangement
# exactly as the honest-significance lattice arranges.
TukeyHSD <- function(x, which, ordered = FALSE, conf.level = 0.95, ...) {
    ## extract the response and the single factor exactly as the aov
    ## lattice arranges
    y <- fitted(x) + residuals(x)
    fmla <- x$formula
    fenv <- attr(fmla, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    rhs <- if (length(fmla) == 2) fmla[[2]] else fmla[[3]]
    g <- eval(rhs, fenv)
    lv <- levels(g)
    ng <- length(lv)
    rdf <- x$df.residual
    rss <- sum(residuals(x)^2)
    mse <- rss / rdf
    means <- numeric(ng)
    counts <- numeric(ng)
    for (li in 1:ng) {
        vals <- y[as.integer(g) == li]
        counts[li] <- length(vals)
        means[li] <- sum(vals) / length(vals)
    }
    pairs <- NULL
    est <- numeric(0)
    sev <- numeric(0)
    pn <- character(0)
    for (a in 1:(ng - 1)) {
        for (b in (a + 1):ng) {
            est <- c(est, means[b] - means[a])
            sev <- c(sev, sqrt(mse / 2 * (1 / counts[a] + 1 / counts[b])))
            pn <- c(pn, paste0(lv[b], "-", lv[a]))
        }
    }
    np <- length(est)
    qq <- qtukey(conf.level, ng, rdf)
    out <- matrix(0, np, 4)
    for (i in 1:np) {
        hw <- qq * sev[i]
        out[i, 1] <- est[i]
        out[i, 2] <- est[i] - hw
        out[i, 3] <- est[i] + hw
        out[i, 4] <- ptukey(abs(est[i]) / sev[i], ng, rdf, lower.tail = FALSE)
    }
    rownames(out) <- pn
    colnames(out) <- c("diff", "lwr", "upr", "p adj")
    structure(list(g = out), class = "TukeyHSD")
}


