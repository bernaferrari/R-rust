# GNU's model.frame.default exactly — the formula variables extracting
# from the data exactly as the terms lattice arranges.
model.frame.default <- function(formula, data = NULL, subset = NULL, na.action = na.fail, drop.unused.levels = FALSE, xlev = NULL, ...) {
    vars <- all.vars(formula)
    out <- list()
    for (v in vars) {
        if (!is.null(data) && v %in% names(data)) {
            out[[v]] <- data[[v]]
        } else {
            out[[v]] <- get(v, envir = environment(formula))
        }
    }
    d <- as.data.frame(out)
    attr(d, "terms") <- terms(formula)
    d
}
model.frame <- function(formula, ...) UseMethod("model.frame")
