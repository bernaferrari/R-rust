## GNU's safe_pchisq/safe_pf exactly as add.R arranges — zero and
## negative degrees of freedom answering NA rather than warning.
safe_pchisq <- function(q, df, ...)
{
    df[df <= 0] <- NA
    pchisq(q=q, df=df, ...)
}
safe_pf <- function(q, df1, ...)
{
    df1[df1 <= 0] <- NA
    pf(q=q, df1=df1, ...)
}

## GNU's check_exact exactly — the essentially-perfect-fit warning.
check_exact <- function(object)
{
    w <- object$weights
    if(is.null(w)) {
        mss <- sum(object$fitted.values^2)
        rss <- sum(object$residuals^2)
    } else {
        mss <- sum(w * object$fitted.values^2)
        rss <- sum(w * object$residuals^2)
    }
    if(rss < 1e-10*mss)
	warning("attempting model selection on an essentially perfect fit is nonsense",
		call. = FALSE)
}

# GNU's extractAIC exactly — the (df, AIC) pair exactly as the penalty
# arrangement arranges.
extractAIC <- function(fit, scale, k = 2, ...) UseMethod("extractAIC")
extractAIC.lm <- function(fit, scale = 0, k = 2, ...)
{
    n <- length(fit$residuals)
    edf <- n  - fit$df.residual
    RSS <- deviance.lm(fit)
    dev <- if(scale > 0) RSS/scale - n else n * log(RSS/n)
    c(edf, dev + k * edf)
}
extractAIC.aov <- extractAIC.lm

extractAIC.glm <- function(fit, scale, k = 2, ...) {
    df <- length(fit$residuals) - fit$df.residual
    c(df, fit$aic + (k - 2) * df)
}

