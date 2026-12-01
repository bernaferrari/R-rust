# GNU's Box.test exactly — the portmanteau statistic over acf values.
Box.test <- function(x, lag = 1, type = c("Box-Pierce", "Ljung-Box"), fitdf = 0) {
    type <- match.arg(type, c("Box-Pierce", "Ljung-Box"))
    cor <- acf(x, lag.max = lag, plot = FALSE)
    n <- sum(!is.na(x))
    PARAMETER <- lag - fitdf
    obs <- cor$acf[2:(lag + 1)]
    if (type == "Box-Pierce") {
        METHOD <- "Box-Pierce test"
        STATISTIC <- n * sum(obs^2)
    } else {
        METHOD <- "Box-Ljung test"
        STATISTIC <- n * (n + 2) * sum(1 / seq.int(n - 1, n - lag) * obs^2)
    }
    PVAL <- 1 - pchisq(STATISTIC, PARAMETER)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}

