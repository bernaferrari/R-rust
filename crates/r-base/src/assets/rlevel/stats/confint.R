# GNU's confint.default exactly — coef plusminus qt(0.975, df) * se exactly
# as the confidence lattice arranges.
confint <- function(object, parm, level = 0.95, ...) UseMethod("confint")
# GNU's confint.default exactly as the normal-quantile interval arranges.
confint.default <- function(object, parm, level = 0.95, ...) {
    cf <- coef(object)
    pnames <- names(cf)
    if (missing(parm))
        parm <- pnames
    else if (is.numeric(parm))
        parm <- pnames[parm]
    V <- vcov(object)
    if (is.null(dimnames(V)))
        dimnames(V) <- list(pnames, pnames)
    a <- (1 - level) / 2
    a <- c(a, 1 - a)
    pct <- .format_perc(a, 3)
    fac <- qnorm(a)
    ci <- array(NA, dim = c(length(parm), 2L), dimnames = list(parm, pct))
    ses <- sqrt(diag(V))[parm]
    ci[] <- cf[parm] + ses %o% fac
    ci
}

confint.lm <- function(object, parm, level = 0.95, ...) {
    cf <- coef(object)
    ses <- sqrt(diag(vcov(object)))
    pnames <- names(ses)
    if (is.matrix(cf))
        cf <- setNames(as.vector(cf), pnames)
    if (missing(parm))
        parm <- pnames
    else if (is.numeric(parm))
        parm <- pnames[parm]
    a <- (1 - level) / 2
    a <- c(a, 1 - a)
    fac <- qt(a, object$df.residual)
    pct <- .format_perc(a, 3)
    ci <- array(NA_real_, dim = c(length(parm), 2L), dimnames = list(parm, pct))
    ci[] <- cf[parm] + ses[parm] %o% fac
    ci
}

