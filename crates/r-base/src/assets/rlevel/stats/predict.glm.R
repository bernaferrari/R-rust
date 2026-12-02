predict.glm <- function(object, newdata = NULL, type = c("link", "response", "terms"), ...) {
    type <- match.arg(type)
    if (type == "terms") stop("term-wise glm predictions are not supported")
    if (...length()) stop("additional predict.glm options are not supported")
    fam <- object$family
    linkinv <- if (is.list(fam) && !is.null(fam$linkinv)) fam$linkinv else function(eta) eta
    if (missing(newdata) || is.null(newdata)) {
        if (type == "response") return(napredict(object$na.action, object$fitted.values))
        eta <- object$linear.predictors
        if (is.null(eta)) eta <- object$fitted.values
        return(napredict(object$na.action, eta))
    }
    eta <- predict.lm(object, newdata)
    if (type == "response") linkinv(eta) else eta
}
