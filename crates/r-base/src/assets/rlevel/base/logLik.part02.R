# GNU's nobs exactly — the observation count exactly as the lattice
# arranges.
nobs <- function(object, ...) UseMethod("nobs")
nobs.default <- function(object, ...) length(object$residuals)

