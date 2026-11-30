# GNU's confint.lm exactly — the t-quantile interval exactly as the
# arrangement arranges.
confint.lm <- function(object, parm, level = 0.95, ...) {
    cf <- coef(object)
    vc <- vcov(object)
    ses <- numeric(length(cf))
    for (j in seq_along(cf)) ses[j] <- sqrt(vc[j, j])
    alpha <- (1 - level) / 2
    q <- qt(1 - alpha, object$df.residual)
    out <- matrix(0, length(cf), 2)
    for (j in seq_along(cf)) {
        out[j, 1] <- cf[j] - q * ses[j]
        out[j, 2] <- cf[j] + q * ses[j]
    }
    rownames(out) <- names(cf)
    colnames(out) <- c(paste0(round(alpha * 100, 4), " %"), paste0(round((1 - alpha) * 100, 4), " %"))
    out
}


