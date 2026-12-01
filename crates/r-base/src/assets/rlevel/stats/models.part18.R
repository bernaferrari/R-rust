# GNU's resid exactly — the residual extractor alias exactly as the
# lattice arranges.
resid <- function(object, ...) UseMethod("resid")
resid.default <- function(object, ...) {
    if (!is.null(object$residuals)) return(object$residuals)
    object$y - object$fitted.values
}
