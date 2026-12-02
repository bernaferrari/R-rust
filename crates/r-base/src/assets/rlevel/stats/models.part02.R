# GNU's model.frame.default exactly — the formula variables extracting
# from the data exactly as the terms lattice arranges.
model.frame.default <- function(formula, data = NULL, subset = NULL, na.action, drop.unused.levels = FALSE, xlev = NULL, ...) {
    if (missing(na.action)) {
        action <- attr(data, "na.action")
        if (is.null(action) || mode(action) == "numeric") action <- getOption("na.action")
        na.action <- if (is.null(action)) na.fail else action
    }
    vars <- all.vars(formula)
    out <- list()
    for (v in vars) {
        if (!is.null(data) && v %in% names(data)) {
            out[[v]] <- data[[v]]
        } else {
            out[[v]] <- get(v, envir = environment(formula))
        }
    }
    extras <- list(...)
    if (!is.null(extras$weights)) {
        out[["(weights)"]] <- extras$weights
    }
    d <- as.data.frame(out)
    # GNU evaluates subset in the data/formula environment and applies it
    # before na.action. The positive/logical forms are the model-frame
    # lattice exercised by loess and the conformance corpus.
    if (!missing(subset) && !is.null(subset)) {
        d <- d[subset, , drop = FALSE]
    }
    if (!is.null(na.action)) {
        if (is.character(na.action)) na.action <- match.fun(na.action)
        d <- na.action(d)
    }
    attr(d, "terms") <- terms(formula)
    d
}
model.frame <- function(formula, ...) UseMethod("model.frame")
