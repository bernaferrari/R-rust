anova.lm <- function(object, ...) {
    y <- object$fitted.values + object$residuals
    n <- length(y)
    r <- object$residuals
    sse <- sum(r^2)
    dfr <- object$df.residual
    fittedv <- object$fitted.values
    ssr <- sum((fittedv - mean(y))^2)
    p <- object$rank - 1
    msr <- ssr / p
    mse <- sse / dfr
    fval <- msr / mse
    pval <- pf(fval, p, dfr, lower.tail = FALSE)
    df_col <- c(p, dfr)
    ss_col <- c(ssr, sse)
    ms_col <- c(msr, mse)
    f_col <- c(fval, NA)
    p_col <- c(pval, NA)
    out <- data.frame(Df = df_col, "Sum Sq" = ss_col, "Mean Sq" = ms_col,
                      "F value" = f_col, "Pr(>F)" = p_col,
                      row.names = c("x", "Residuals"), check.names = FALSE)
    class(out) <- c("anova", "data.frame")
    out
}


