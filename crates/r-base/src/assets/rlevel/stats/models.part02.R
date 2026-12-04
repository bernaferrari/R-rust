# GNU's model.frame.default exactly — the terms object's variable expression
# list evaluates inside the supplied data so transformed terms such as log(x)
# become columns under their deparsed expression names. The implementation is
# R-level here but follows GNU's arrangement: terms first, predvars/variables
# evaluation second, extras through the parenthesized names third, subset and
# na.action last, with the terms object carried on the resulting frame.
model.frame.default <- function(formula, data = NULL, subset = NULL, na.action, drop.unused.levels = FALSE, xlev = NULL, ...) {
    if (missing(formula)) {
        if (!missing(data) && inherits(data, "data.frame") && length(attr(data, "terms")))
            return(data)
        formula <- as.formula(data)
    } else if (missing(data) && inherits(formula, "data.frame")) {
        if (length(attr(formula, "terms"))) return(formula)
        data <- formula
        formula <- as.formula(data)
    } else {
        formula <- as.formula(formula)
    }
    if (missing(na.action)) {
        action <- attr(data, "na.action")
        if (is.null(action) || mode(action) == "numeric") action <- getOption("na.action")
        na.action <- if (is.null(action)) na.fail else action
    }
    if (missing(data)) {
        data <- environment(formula)
    } else if (!is.data.frame(data) && !is.environment(data) &&
               !is.null(attr(data, "class"))) {
        data <- as.data.frame(data)
    } else if (is.array(data)) {
        stop("'data' must be a data.frame, not a matrix or an array")
    }
    if (!is.data.frame(data) && !is.environment(data) && !is.list(data) && !is.null(data))
        stop("'data' must be a data.frame, environment, or list")
    if (!inherits(formula, "terms")) formula <- terms(formula, data = data)
    env <- environment(formula)
    vars <- attr(formula, "variables")
    predvars <- attr(formula, "predvars") %||% vars
    variables <- eval(predvars, data, env)
    varnames <- character(max(0L, length(vars) - 1L))
    if (length(vars) >= 2L) {
        for (i in 2L:length(vars)) {
            varnames[i - 1L] <- paste(deparse(vars[[i]]), collapse = " ")
        }
    }
    names(variables) <- varnames
    extras.call <- substitute(list(...))
    extranames <- names(extras.call[-1L])
    extras <- eval(extras.call, data, env)
    if (length(extras)) {
        if (!is.null(extranames)) {
            fixed <- extranames
            nonempty <- nzchar(fixed)
            fixed[nonempty] <- paste0("(", fixed[nonempty], ")")
            names(extras) <- fixed
        }
        variables <- c(variables, extras)
    }
    d <- as.data.frame(variables, optional = TRUE)
    if (!missing(subset)) {
        subset.value <- eval(substitute(subset), data, env)
        if (!is.null(subset.value)) d <- d[subset.value, , drop = FALSE]
    }
    if (!is.null(na.action)) {
        if (is.character(na.action)) na.action <- match.fun(na.action)
        d <- na.action(d)
    }
    attr(d, "terms") <- formula
    d
}
model.frame <- function(formula, ...) UseMethod("model.frame")
