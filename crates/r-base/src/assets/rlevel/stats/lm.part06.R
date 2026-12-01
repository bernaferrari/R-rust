sigma.lm <- function(object, ...) {
    r <- object$residuals
    sqrt(sum(r^2) / object$df.residual)
}


