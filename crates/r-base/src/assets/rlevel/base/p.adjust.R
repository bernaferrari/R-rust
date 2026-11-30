# GNU's p.adjust exactly as the correction lattice arranges.
p.adjust.methods <- c("holm", "hochberg", "hommel", "bonferroni", "BH", "BY", "fdr", "none")
p.adjust <- function(p, method = p.adjust.methods, n = length(p)) {
    method <- match.arg(method, p.adjust.methods)
    if (method == "fdr") method <- "BH"
    p0 <- p
    nna <- !is.na(p)
    p <- p[nna]
    lp <- length(p)
    if (n <= 1) return(p0)
    adjusted <- switch(method,
        bonferroni = pmin(1, n * p),
        holm = {
            i <- seq_len(lp)
            o <- order(p)
            ro <- order(o)
            pmin(1, cummax((n + 1 - i) * p[o]))[ro]
        },
        hochberg = {
            i <- lp:1
            o <- order(p, decreasing = TRUE)
            ro <- order(o)
            pmin(1, cummin((n + 1 - i) * p[o]))[ro]
        },
        BH = {
            i <- lp:1
            o <- order(p, decreasing = TRUE)
            ro <- order(o)
            pmin(1, cummin(n / i * p[o]))[ro]
        },
        none = p,
        p)
    p0[nna] <- adjusted
    p0
}

