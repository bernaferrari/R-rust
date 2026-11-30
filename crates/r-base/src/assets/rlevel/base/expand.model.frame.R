# GNU's expand.model.frame exactly — the new-term evaluation exactly as
# the arrangement arranges.
expand.model.frame <- function(model, extras, ...) {
    vars <- all.vars(extras)
    out <- list()
    fenv <- attr(model$formula, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    for (v in vars) {
        out[[v]] <- eval(as.name(v), fenv)
    }
    out
}


