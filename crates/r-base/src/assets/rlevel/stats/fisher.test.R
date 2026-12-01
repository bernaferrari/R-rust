# GNU's fisher.test 2x2 exactly — hypergeometric enumeration over the
# tables with margins fixed, summing probabilities not exceeding the
# observed table's exactly as the odds-ratio lattice arranges.
fisher.test <- function(x, ...) {
    nr <- nrow(x)
    nc <- ncol(x)
    if (nr != 2 || nc != 2) stop("only 2x2 tables supported in this port")
    m <- sum(x[, 1])
    n <- sum(x[, 2])
    k <- sum(x[1, ])
    x00 <- x[1, 1]
    N <- m + n
    lo <- max(0, k - n)
    hi <- min(k, m)
    support <- lo:hi
    # hypergeometric probabilities exactly as dhyper(x, m, n, k)
    logdc <- lchoose(m, support) + lchoose(n, k - support) - lchoose(N, k)
    d <- exp(logdc)
    p.obs <- exp(lchoose(m, x00) + lchoose(n, k - x00) - lchoose(N, k))
    PVAL <- sum(d[d <= p.obs * (1 + 1e-7)])
    structure(list(p.value = PVAL,
                   method = "Fisher's Exact Test for Count Data"),
              class = "htest")
}


