## GNU's deviance.lm verbatim from src/library/stats/R/lm.R.
deviance.lm <- function(object, ...)
    sum(residuals(object, type="deviance")^2, na.rm=TRUE)
