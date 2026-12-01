# GNU's sigma.default exactly — the residual scale estimate exactly as
# the deviance-over-df arrangement arranges.
sigma.default <- function(object, ...) {
    df <- object$nobs - length(object$coefficients)
    sqrt(object$deviance / df)
}

