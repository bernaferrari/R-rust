# GNU's dummy.coef exactly — the coefficient lattice exactly as the
# arrangement arranges.
dummy.coef <- function(object, ...) UseMethod("dummy.coef")
dummy.coef.lm <- function(object, ...) {
    cf <- coef(object)
    fenv <- attr(object$formula, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    rhs <- if (length(object$formula) == 2) object$formula[[2]] else object$formula[[3]]
    out <- list()
    fnames <- character(0)
    if (is.symbol(rhs)) {
        v <- eval(rhs, fenv)
        if (is.factor(v)) fnames <- c(fnames, deparse(rhs))
    } else if (is.call(rhs)) {
        ## collect term symbols through the plus arrangement
        collect <- function(node) {
            if (is.call(node) && identical(node[[1]], as.name("+"))) {
                c(collect(node[[2]]), collect(node[[3]]))
            } else if (is.symbol(node)) deparse(node) else character(0)
        }
        for (tm in collect(rhs)) {
            v <- eval(as.name(tm), fenv)
            if (is.factor(v)) fnames <- c(fnames, tm)
        }
    }
    ## intercept exactly as GNU arranges
    inm <- names(cf)
    for (nm in inm) {
        base <- nm
        isfactorcoef <- FALSE
        for (fn in fnames) {
            v <- eval(as.name(fn), fenv)
            for (lv in levels(v)) {
                if (nm == paste0(fn, lv)) {
                    if (!(fn %in% names(out))) {
                        out[[fn]] <- rep(0, length(levels(v)))
                        names(out[[fn]]) <- levels(v)
                    }
                    out[[fn]][lv] <- cf[nm]
                    isfactorcoef <- TRUE
                }
            }
        }
        if (!isfactorcoef) {
            out[[nm]] <- cf[nm]
        }
    }
    ## zero-fill any missing factor levels exactly as the baseline arranges
    for (fn in fnames) {
        if (!(fn %in% names(out))) {
            v <- eval(as.name(fn), fenv)
            out[[fn]] <- rep(0, length(levels(v)))
            names(out[[fn]]) <- levels(v)
        }
    }
    out
}

