## GNU's sigma.default verbatim from src/library/stats/R/vcov.R.
sigma.default <- function (object, use.fallback=TRUE, ...)
    sqrt(deviance(object, ...) /
         (nobs(object, use.fallback=use.fallback) - sum(!is.na(coef(object)))))


## GNU's sigma methods verbatim from src/library/stats/R/vcov.R. GNU has no
## sigma.lm method: lm objects deliberately use the deviance/nobs fallback.
sigma.mlm <- function (object, ...)
    sqrt(colSums(object$residuals^2) / object$df.residual)

sigma.glm <- function(object, ...)
    sqrt(summary(object)$dispersion)
