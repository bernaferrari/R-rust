.lm.data.env <- function(fenv, data) {
    if (missing(data) || is.null(data)) return(fenv)
    if (is.environment(data)) return(data)
    ee <- new.env(parent = fenv)
    for (nm in names(data)) assign(nm, data[[nm]], envir = ee)
    ee
}

# Evaluate model variables and row controls in the same data/formula scope.
.lm.model.frame <- function(formula, data, controls) {
    if (!inherits(formula, "formula") || length(formula) != 3L)
        stop("a two-sided formula is required")
    fenv <- .lm.data.env(environment(formula), data)
    terms <- .lm.terms(formula[[3L]], data, formula[[2L]])
    response <- eval(formula[[2L]], fenv)
    n <- NROW(response)
    rows <- if (is.data.frame(data)) row.names(data) else names(response)
    if (is.null(rows) || length(rows) != n) rows <- as.character(seq_len(n))
    variables <- setNames(list(response), paste(deparse(formula[[2L]]), collapse = " "))
    offsets <- character()
    for (term in names(terms$nodes)) {
        node <- terms$nodes[[term]]
        value <- eval(node, fenv)
        if (NROW(value) != n) stop("variable lengths differ (found for '", term, "')")
        if (is.call(node) && identical(node[[1L]], quote(offset))) {
            offsets <- c(offsets, term)
        }
        variables[term] <- list(value)
    }

    for (key in c("weights", "offset")) {
        value <- if (is.null(controls[[key]])) NULL else eval(controls[[key]], fenv)
        if (!is.null(value)) {
            if (NROW(value) != n) stop("variable lengths differ (found for '(", key, ")')")
            variables[paste0("(", key, ")")] <- list(value)
        }
    }
    if (!is.null(variables[["(offset)"]])) offsets <- c(offsets, "(offset)")

    frame <- structure(variables, class = "data.frame", row.names = rows)
    if (!is.null(controls$subset)) {
        selected <- eval(controls$subset, fenv)
        if (!is.null(selected)) frame <- frame[selected, , drop = FALSE]
    }
    frame <- .lm.apply.na.action(frame, data, controls, fenv)
    for (i in seq_along(frame)) {
        if (is.factor(frame[[i]])) frame[[i]] <- droplevels(frame[[i]])
    }
    model_terms <- terms(formula, data = data)
    attr(model_terms, "intercept") <- as.integer(terms$intercept)
    ## GNU's model.frame arrangement stamps the variable expressions and
    #  post-na.action storage classes onto the terms object carried by the
    #  frame; drop1/update/predict all read that lattice rather than the
    #  original dot-containing call formula.
    attr(model_terms, "predvars") <- attr(model_terms, "variables")
    class_names <- names(frame)
    class_values <- vapply(frame, .MFclass, "")
    names(class_values) <- class_names
    attr(model_terms, "dataClasses") <- class_values
    attr(frame, "terms") <- model_terms
    list(frame = frame, terms = terms$nodes, offsets = offsets, intercept = terms$intercept)
}

.lm.terms <- function(rhs, data = NULL, response = NULL) {
    intercept <- TRUE
    collect <- function(node, add = TRUE) {
        if (is.numeric(node) && length(node) == 1L) {
            if (node == 1) intercept <<- add
            else if (node == 0) intercept <<- !add
            else stop("invalid numeric term in lm formula")
            return(list())
        }
        if (is.call(node)) {
            op <- as.character(node[[1L]])
            if (op == "(") return(collect(node[[2L]], add))
            if (op == "+" || op == "-") {
                if (length(node) == 2L) return(collect(node[[2L]], add == (op == "+")))
                left <- collect(node[[2L]], add)
                right <- collect(node[[3L]], add == (op == "+"))
                if (op == "+") return(c(left, right))
                return(left[!(names(left) %in% names(right))])
            }
            if (op %in% c("*", ":", "^", "/", "%in%"))
                stop("this formula operator is not supported in lm: ", op)
        }
        if (identical(node, quote(.))) {
            if (is.null(data) || is.null(names(data)))
                stop("'.' in an lm formula requires named data")
            response_name <- if (is.null(response)) "" else paste(deparse(response), collapse = " ")
            pool <- names(data)[names(data) != response_name]
            return(setNames(lapply(pool, as.name), pool))
        }
        setNames(list(node), paste(deparse(node), collapse = " "))
    }
    nodes <- collect(rhs)
    list(nodes = nodes[!duplicated(names(nodes))], intercept = intercept)
}

.lm.apply.na.action <- function(frame, data, controls, fenv) {
    if (!("na.action" %in% names(controls))) {
        action <- attr(data, "na.action")
        if (is.null(action) || mode(action) == "numeric") action <- getOption("na.action")
        if (is.null(action)) action <- na.fail
    } else {
        action <- eval(controls[["na.action"]], fenv)
    }
    if (is.null(action)) return(frame)
    if (is.character(action)) action <- get(action, envir = fenv, mode = "function")
    action(frame)
}

.lm.weights <- function(frame) {
    w <- frame[["(weights)"]]
    if (is.null(w)) return(NULL)
    w <- as.vector(w)
    if (!is.numeric(w)) stop("'weights' must be a numeric vector")
    if (any(w < 0, na.rm = TRUE)) stop("negative weights not allowed")
    w
}

.lm.offset <- function(frame, keys) {
    off <- NULL
    for (key in keys) {
        value <- frame[[key]]
        if (!is.numeric(value)) stop("'offset' must be numeric")
        off <- if (is.null(off)) value else off + value
    }
    off
}

.lm.design <- function(parsed) {
    frame <- parsed$frame
    design_terms <- parsed$terms[!(names(parsed$terms) %in% parsed$offsets)]
    design <- .design.build(design_terms, NULL, nrow(frame),
                            variables = frame, intercept = parsed$intercept)
    X <- design$X
    colnames(X) <- design$cnames
    rownames(X) <- row.names(frame)
    attr(X, "assign") <- design$assign
    list(X = X, terms = design_terms)
}

lm <- function(formula, data, subset, weights, na.action, method = "qr",
               model = TRUE, x = FALSE, y = FALSE, qr = TRUE, singular.ok = TRUE,
               contrasts = NULL, offset, ...) {
    call <- match.call()
    data <- if (missing(data)) NULL else data
    parsed <- .lm.model.frame(formula, data, as.list(call))
    frame <- parsed$frame
    if (method == "model.frame") return(frame)
    if (method != "qr")
        warning(gettextf("method = '%s' is not supported. Using 'qr'", method), domain = NA)
    if (!is.null(contrasts)) stop("custom contrasts are not supported in lm")

    response <- frame[[1L]]
    w <- .lm.weights(frame)
    off <- .lm.offset(frame, parsed$offsets)
    design <- .lm.design(parsed)
    X <- design$X
    rows <- row.names(frame)
    mlm <- is.matrix(response)
    if (mlm) {
        rownames(response) <- rows
    } else {
        names(response) <- rows
    }
    fit <- if (!ncol(X)) {
        fitted <- if (is.null(off)) 0 * response else off
        list(coefficients = if (mlm) matrix(NA_real_, 0L, ncol(response)) else numeric(),
             residuals = response - fitted, fitted.values = fitted, weights = w,
             rank = 0L, df.residual = if (is.null(w)) NROW(response) else sum(w != 0))
    } else if (is.null(w)) lm.fit(X, response, offset = off, singular.ok = singular.ok, ...)
           else lm.wfit(X, response, w, offset = off, singular.ok = singular.ok, ...)
    if (is.matrix(fit$fitted.values)) {
        if (NROW(fit$fitted.values) == length(rows)) {
            rownames(fit$fitted.values) <- rows
            rownames(fit$residuals) <- rows
        }
    } else if (length(fit$fitted.values) == length(rows)) {
        names(fit$fitted.values) <- rows
        names(fit$residuals) <- rows
    }
    fit$terms <- attr(frame, "terms")
    fit$na.action <- attr(frame, "na.action")
    fit$offset <- off
    fit$call <- call
    fit$formula <- formula
    fit$x.matrix <- X
    factor_columns <- lapply(frame[names(design$terms)], function(column) {
        if (is.character(column)) column <- factor(column)
        if (is.factor(column)) levels(column) else NULL
    })
    fit$xlevels <- factor_columns[!vapply(factor_columns, is.null, NA)]
    fit$aliased <- if (is.matrix(fit$coefficients)) is.na(fit$coefficients[, 1L]) else is.na(fit$coefficients)
    # Existing model methods use the fitted response even when y was omitted.
    fit$y <- response
    if (model) fit$model <- frame
    if (x) fit$x <- X
    if (!qr) fit$qr <- NULL
    class(fit) <- if (mlm) c("mlm", "lm") else "lm"
    fit
}

# Reuse the fitted design when predicting the training observations.
predict.lm <- function(object, newdata, ...) {
    if (missing(newdata)) return(napredict(object$na.action, object$fitted.values))
    if (...length()) stop("additional predict.lm options are not supported")
    formula <- object$formula
    if (is.null(formula)) formula <- formula(object)
    fenv <- .lm.data.env(environment(formula), newdata)
    parsed <- .lm.terms(formula[[3L]])
    nodes <- parsed$nodes
    offset_terms <- vapply(nodes, function(node) {
        is.call(node) && identical(node[[1L]], quote(offset))
    }, FALSE)
    variables <- lapply(nodes[!offset_terms], function(node) eval(node, fenv))
    for (key in intersect(names(variables), names(object$xlevels))) {
        fitted_levels <- object$xlevels[[key]]
        value <- as.character(variables[[key]])
        if (any(!is.na(value) & !(value %in% fitted_levels)))
            stop("new factor level in '", key, "'")
        variables[[key]] <- factor(value, levels = fitted_levels)
    }
    n <- if (is.data.frame(newdata)) nrow(newdata)
         else if (length(variables)) NROW(variables[[1L]])
         else NROW(object$fitted.values)
    design <- .design.build(nodes[!offset_terms], NULL, n, variables, parsed$intercept)
    beta <- object$coefficients
    if (is.matrix(beta)) {
        beta[is.na(beta)] <- 0
        pred <- design$X %*% beta
    } else {
        keep <- !is.na(beta)
        pred <- if (any(keep)) as.vector(design$X[, keep, drop = FALSE] %*% beta[keep])
                else rep.int(0, n)
    }
    for (node in nodes[offset_terms]) pred <- pred + eval(node, fenv)
    offset_call <- as.list(object$call)[["offset"]]
    if (!is.null(offset_call)) pred <- pred + eval(offset_call, fenv)
    if (is.data.frame(newdata)) {
        if (is.matrix(pred)) rownames(pred) <- row.names(newdata)
        else names(pred) <- row.names(newdata)
    }
    pred
}
