# GNU's model.extract exactly as the frame-component extraction arranges.
model.extract <- function(frame, component) {
    component <- as.character(substitute(component))
    rval <- switch(component, response = model.response(frame),
        offset = model.offset(frame), frame[[paste0("(", component, ")")]])
    if (!is.null(rval)) {
        if (length(rval) == nrow(frame))
            names(rval) <- attr(frame, "row.names")
        else if (is.matrix(rval) && nrow(rval) == nrow(frame)) {
            t1 <- dimnames(rval)
            dimnames(rval) <- list(attr(frame, "row.names"), t1[[2L]])
        }
    }
    rval
}

# GNU's get_all_vars exactly as the variable-collection arrangement arranges.
get_all_vars <- function(formula, data = NULL, ...) {
    if (missing(formula)) {
        if (!missing(data) && inherits(data, "data.frame") &&
            length(attr(data, "terms")))
            return(data)
        formula <- as.formula(data)
    }
    else if (missing(data) && inherits(formula, "data.frame")) {
        if (length(attr(formula, "terms")))
            return(formula)
        data <- formula
        formula <- as.formula(data)
    }
    formula <- as.formula(formula)
    if (missing(data))
        data <- environment(formula)
    else if (!is.data.frame(data) && !is.environment(data) &&
        !is.null(attr(data, "class")))
        data <- as.data.frame(data)
    if (!inherits(formula, "terms"))
        formula <- terms(formula, data = data)
    env <- environment(formula)
    varnames <- all.vars(formula)
    variables <- lapply(lapply(varnames, as.name), eval, data, env)
    extras <- substitute(list(...))
    extranames <- names(extras[-1L])
    x <- variables
    nms.x <- c(varnames, extranames)
    nr_x <- if (length(x)) max(vapply(x, NROW, integer(1L))) else 0L
    x <- structure(x, names = nms.x[seq_len(length(x))],
                   class = "data.frame", row.names = .set_row_names(nr_x))
    x
}

# GNU's drop.terms exactly as the terms-object surgery arranges.
drop.terms <- function(termobj, dropx = NULL, keep.response = FALSE) {
    if (!length(dropx))
        if (keep.response)
            termobj
        else delete.response(termobj)
    else {
        if (!inherits(termobj, "terms"))
            stop("'termobj' must be a object of class terms")
        response <- attr(termobj, "response")
        newformula <- attr(termobj, "term.labels")[-dropx]
        if (!is.null(off <- attr(termobj, "offset")))
            newformula <- c(newformula, as.character(attr(termobj,
                "variables")[off + 1L]))
        newformula <- reformulate(newformula, response = if (response &&
            keep.response)
            termobj[[2L]], intercept = attr(termobj, "intercept"),
            env = environment(termobj))
        result <- terms(newformula)
        dropOpt <- if (response && !keep.response)
            c(response, dropx + length(response))
        else dropx + max(response)
        if (!is.null(predvars <- attr(termobj, "predvars"))) {
            attr(result, "predvars") <- predvars[-(dropOpt + 1)]
        }
        if (!is.null(dataClasses <- attr(termobj, "dataClasses"))) {
            attr(result, "dataClasses") <- dataClasses[-dropOpt]
        }
        result
    }
}

# GNU's delete.response exactly as the terms-object surgery arranges.
delete.response <- function(termobj) {
    a <- attributes(termobj)
    y <- a$response
    if (!is.null(y) && y) {
        termobj[[2L]] <- NULL
        a$response <- 0
        a$variables <- a$variables[-(1 + y)]
        a$predvars <- a$predvars[-(1 + y)]
        if (length(a$factors))
            a$factors <- a$factors[-y, , drop = FALSE]
        if (length(a$offset))
            a$offset <- ifelse(a$offset > y, a$offset - 1, a$offset)
        if (length(a$specials))
            for (i in seq_along(a$specials)) {
                b <- a$specials[[i]]
                a$specials[[i]] <- ifelse(b > y, b - 1, b)
            }
        attributes(termobj) <- a
    }
    termobj
}


# GNU's [.terms exactly as the terms-object surgery arranges — the
# selected term labels rebuilding through reformulate and terms() exactly
# as the arrangement arranges, predvars/dataClasses re-indexed with the
# response-aware offset arithmetic exactly as GNU's addindex arranges.
`[.terms` <- function(termobj, i) {
    resp <- if (attr(termobj, "response")) termobj[[2L]]
    newformula <- attr(termobj, "term.labels")[i]
    if (!is.null(off <- attr(termobj, "offset")))
        newformula <- c(newformula,
                        as.character(attr(termobj, "variables")[off + 1L]))
    if (length(newformula) == 0L) newformula <- "1"
    newformula <- reformulate(newformula, resp, attr(termobj, "intercept"),
                              environment(termobj))
    result <- terms(newformula, specials = names(attr(termobj, "specials")))

    addindex <- function(index, offset)
        ifelse(index < 0, index - offset,
               ifelse(index == 0, 0, index + offset))

    if (is.logical(i))
        i <- which(rep_len(i, length.out = length(attr(termobj, "term.labels"))))

    response <- attr(termobj, "response")
    if (response)
        iOpt <- c(if (max(i) > 0) response,
                  addindex(i, max(response)))
    else
        iOpt <- i

    if (!is.null(predvars <- attr(termobj, "predvars")))
        attr(result, "predvars") <- predvars[c(if (max(iOpt) > 0) 1,
                                               addindex(iOpt, 1))]

    if (!is.null(dataClasses <- attr(termobj, "dataClasses")))
        attr(result, "dataClasses") <- dataClasses[iOpt]

    result
}
