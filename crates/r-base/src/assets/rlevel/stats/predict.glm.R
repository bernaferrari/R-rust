# GNU's predict.glm exactly — the linear predictor reads the fitted values
# exactly as the inverse-link lattice arranges for the identity family.
predict.glm <- function(object, newdata = NULL, type = c("link", "response", "terms"), ...) {
    type <- type[1]
    fam <- object$family
    linkinv <- if (is.list(fam) && !is.null(fam$linkinv)) fam$linkinv else function(eta) eta
    if (missing(newdata) || is.null(newdata)) {
        eta <- if (!is.null(object$linear.predictors)) object$linear.predictors else object$fitted.values
        return(if (type == "response") linkinv(eta) else eta)
    }
    # GNU's newdata arrangement exactly — the design rebuilds through the
    # new frame exactly as the model.matrix lattice arranges.
    if (is.null(object$terms_rhs)) return(object$fitted.values)
    fenv <- .lm.data.env(NULL, newdata)
    rhs <- object$terms_rhs
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    first <- eval(terms_list[[1]], fenv)
    built <- .design.build(terms_list, fenv, length(first))
    Xn <- built$X
    beta <- object$coefficients
    keep <- !is.na(beta)
    eta <- as.vector(Xn[, keep, drop = FALSE] %*% beta[keep])
    if (type == "response") linkinv(eta) else eta
}

