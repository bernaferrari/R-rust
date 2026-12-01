# GNU's PP.test exactly — the Phillips-Perron regression lattice with the
# long-run variance correction and the critical-value interpolation.
PP.test <- function(x, lshort = TRUE) {
    z <- embed(x, 2)
    yt <- z[, 1]
    yt1 <- z[, 2]
    n <- length(yt)
    u <- (1:n) - n / 2
    # OLS of yt on (1, u, yt1) exactly as lm arranges — coefficients and
    # standard errors through the X'X inverse lattice
    X <- cbind(rep(1, n), u, yt1)
    XtX <- t(X) %*% X
    XtXi <- solve(XtX)
    cf <- XtXi %*% t(X) %*% yt
    fittedv <- X %*% cf
    residu <- yt - fittedv
    sigma2 <- sum(residu^2) / (n - 3)
    se <- sqrt(diag(XtXi) * sigma2)
    coef1 <- cf[3]
    se1 <- se[3]
    tstat <- (coef1 - 1) / se1
    ures <- residu
    ssqru <- sum(ures^2) / n
    l <- if (lshort) trunc(4 * (n / 100)^0.25) else trunc(12 * (n / 100)^0.25)
    # pp_sum exactly — the Bartlett-weighted autocovariance correction
    acc <- 0
    for (j in 1:l) {
        w <- 1 - j / (l + 1)
        cv <- 0
        for (t in (j + 1):n) cv <- cv + ures[t] * ures[t - j]
        acc <- acc + 2 * w * cv / n
    }
    ssqrtl <- ssqru + acc
    n2 <- n^2
    trm1 <- n2 * (n2 - 1) * sum(yt1^2) / 12
    trm2 <- n * sum(yt1 * (1:n))^2
    trm3 <- n * (n + 1) * sum(yt1 * (1:n)) * sum(yt1)
    trm4 <- (n * (n + 1) * (2 * n + 1) * sum(yt1)^2) / 6
    Dx <- trm1 - trm2 + trm3 - trm4
    STAT <- sqrt(ssqru) / sqrt(ssqrtl) * tstat - (n^3) / (4 * sqrt(3) * sqrt(Dx) * sqrt(ssqrtl)) * (ssqrtl - ssqru)
    table <- -cbind(c(4.38,4.15,4.04,3.99,3.98,3.96),
                   c(3.95,3.80,3.73,3.69,3.68,3.66),
                   c(3.60,3.50,3.45,3.43,3.42,3.41),
                   c(3.24,3.18,3.15,3.13,3.13,3.12),
                   c(1.14,1.19,1.22,1.23,1.24,1.25),
                   c(0.80,0.87,0.90,0.92,0.93,0.94),
                   c(0.50,0.58,0.62,0.64,0.65,0.66),
                   c(0.15,0.24,0.28,0.31,0.32,0.33))
    tablen <- 8
    tableT <- c(25,50,100,250,500,100000)
    tablep <- c(0.01,0.025,0.05,0.10,0.90,0.95,0.975,0.99)
    tableipl <- numeric(tablen)
    for (i in 1:tablen) {
        tableipl[i] <- approx(tableT, table[, i], n, rule = 2)$y
    }
    PVAL <- approx(tableipl, tablep, STAT, rule = 2)$y
    PARAMETER <- l
    structure(list(statistic = structure(STAT, names = "Dickey-Fuller"),
                   parameter = structure(PARAMETER, names = "Truncation lag parameter"),
                   p.value = PVAL,
                   method = "Phillips-Perron Unit Root Test"),
              class = "htest")
}


