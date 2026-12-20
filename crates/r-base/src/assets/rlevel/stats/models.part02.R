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
    varnames <- .Internal(rportModelVariableNames(vars))
    if (is.null(varnames)) {
        varnames <- character(max(0L, length(vars) - 1L))
        if (length(vars) >= 2L)
            for (i in 2L:length(vars)) varnames[i - 1L] <- deparse2(vars[[i]])
    }
    names(variables) <- varnames
    if (is.null(attr(formula, "predvars"))) {
        for (i in seq_along(varnames))
            predvars[[i + 1L]] <- makepredictcall(variables[[i]], vars[[i + 1L]])
        attr(formula, "predvars") <- predvars
    }
    ## A model without weights or offsets has no extra expressions to
    ## substitute, name or evaluate in the data environment.
    if (...length()) {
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
    }
    d <- NULL
    if (!is.data.frame(data) || .row_names_info(data, 1L) <= 0L)
        d <- .Internal(rportFrameFromColumns(variables))
    if (is.null(d)) {
        if (length(variables)) {
            vn <- names(variables)
            for (i in seq_along(variables)) {
                vi <- variables[[i]]
                if (is.null(vi) || !is.atomic(vi)) {
                    stop(gettextf("invalid type (%s) for variable '%s'", typeof(vi), vn[i]),
                         domain = NA)
                }
            }
        }
        nr_vars <- if (length(variables))
            max(vapply(variables, NROW, integer(1L)))
        else if (is.data.frame(data))
            .row_names_info(data, 2L)
        else 0L
        rn_vars <- if (is.data.frame(data) && .row_names_info(data, 1L) > 0L && .row_names_info(data, 2L) == nr_vars) {
            attr(data, "row.names")
        } else if (!is.data.frame(data) && attr(formula, "response") > 0L) {
            response <- variables[[attr(formula, "response")]]
            labels <- if (is.matrix(response)) rownames(response) else names(response)
            if (!is.null(labels) && length(labels) == nr_vars) labels else .set_row_names(nr_vars)
        } else {
            .set_row_names(nr_vars)
        }
        d <- structure(variables, class = "data.frame", row.names = rn_vars)
    }
    if (!missing(subset)) {
        subset.value <- eval(substitute(subset), data, env)
        if (!is.null(subset.value)) d <- d[subset.value, , drop = FALSE]
    }
    if (!is.null(na.action)) {
        if (is.character(na.action)) na.action <- match.fun(na.action)
        d <- na.action(d)
    }
    ## GNU's post-construction factor-level fixup. xlev is authoritative
    ## when supplied; otherwise drop.unused.levels applies factor subsetting
    ## to every factor column that actually has unused levels.
    classes <- NULL
    if (length(xlev)) {
        for (nm in names(xlev)) {
            if (!is.null(xl <- xlev[[nm]])) {
                xi <- d[[nm]]
                if (is.character(xi)) xi <- as.factor(xi)
                if (!is.factor(xi) || is.null(nxl <- levels(xi))) {
                    warning(sprintf("variable '%s' is not a factor", nm), domain = NA)
                } else {
                    xi <- xi[, drop = TRUE]
                    nxl <- levels(xi)
                    if (any(m <- is.na(match(nxl, xl))))
                        stop(sprintf("factor %s has new level %s", nm,
                                     paste(nxl[m], collapse = ", ")), domain = NA)
                    d[[nm]] <- factor(xi, levels = xl, exclude = NULL)
                }
            }
        }
    } else {
        classes <- .Internal(rportModelFrameClasses(d))
        if (is.null(classes) && drop.unused.levels)
            d <- .drop_unused_frame_levels(d)
    }
    attr(formula, "dataClasses") <- classes %||% vapply(d, .MFclass, "")
    attr(d, "terms") <- formula
    d
}
model.frame <- function(formula, ...) UseMethod("model.frame")

# lm requests drop.unused.levels after subsetting and na.action. Keep
# its model-frame path and model.frame.default in sync.
.drop_unused_frame_levels <- function(data) {
    for (nm in names(data)) {
        x <- data[[nm]]
        if (is.factor(x) && length(unique(x[!is.na(x)])) < length(levels(x))) {
            ctr <- attr(x, "contrasts")
            data[[nm]] <- x[, drop = TRUE]
            if (!identical(attr(data[[nm]], "contrasts"), ctr))
                warning(gettextf("contrasts dropped from factor %s due to missing levels",
                                 nm), domain = NA, call. = FALSE)
        }
    }
    data
}
