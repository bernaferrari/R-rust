# GNU's prop.trend.test exactly — the weighted regression sum-of-squares
# for the score term with inverse-variance weights n/(p(1-p)) exactly as
# the anova of the weighted lm arranges.
prop.trend.test <- function(x, n, score = seq_along(x)) {
    p <- sum(x) / sum(n)
    w <- n / p / (1 - p)
    freq <- x / n
    # weighted simple linear regression of freq on score: the regression
    # sum of squares exactly as the weighted anova arranges
    sw <- sum(w)
    xbar <- sum(w * score) / sw
    ybar <- sum(w * freq) / sw
    sxy <- sum(w * (score - xbar) * (freq - ybar))
    sxx <- sum(w * (score - xbar)^2)
    STATISTIC <- sxy^2 / sxx
    PVAL <- pchisq(STATISTIC, 1, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(1, names = "df"),
                   p.value = PVAL,
                   method = "Chi-squared Test for Trend in Proportions"),
              class = "htest")
}


