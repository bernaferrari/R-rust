# GNU's AIC/BIC exactly — the information criteria over the logLik lattice
# exactly as the penalty arrangements arrange.
AIC <- function(object, ..., k = 2) UseMethod("AIC")
AIC.logLik <- function(object, ..., k = 2) {
    df <- attr(object, "df")
    -2 * as.numeric(object) + k * df
}
AIC.default <- function(object, ..., k = 2) {
    ll <- logLik(object)
    df <- attr(ll, "df")
    -2 * as.numeric(ll) + k * df
}
BIC <- function(object, ...) UseMethod("BIC")
BIC.logLik <- function(object, ...) {
    df <- attr(object, "df")
    nobs <- attr(object, "nobs")
    -2 * as.numeric(object) + log(nobs) * df
}
BIC.default <- function(object, ...) {
    ll <- logLik(object)
    df <- attr(ll, "df")
    nobs <- attr(ll, "nobs")
    -2 * as.numeric(ll) + log(nobs) * df
}
