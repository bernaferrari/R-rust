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
    collect <- function(node) {
        if (is.call(node) && length(node) == 3L) {
            op <- as.character(node[[1L]])
            if (op == "+") return(c(collect(node[[2L]]), collect(node[[3L]])))
            if (op == "-") {
                left <- collect(node[[2L]])
                right <- collect(node[[3L]])
                return(left[!(names(left) %in% names(right))])
            }
            if (op %in% c("*", ":", "^", "/", "%in%"))
                stop("this formula operator is not supported in lm: ", op)
        }
        setNames(list(node), paste(deparse(node), collapse = " "))
    }

    rhs <- formula[[3L]]
    if (any(all.vars(rhs) == "."))
        stop("'.' in an lm formula is not supported")
    intercept <- TRUE
    terms <- collect(rhs)
    if (length(terms)) {
        constants <- names(terms)[names(terms) %in% c("0", "1", "-1")]
        if (length(constants)) intercept <- tail(constants, 1L) == "1"
    }
    if (is.call(rhs) && identical(rhs[[1L]], quote(`-`)) &&
        length(rhs) == 3L && is.numeric(rhs[[3L]]) && rhs[[3L]] == 1)
        intercept <- FALSE
    terms <- terms[!duplicated(names(terms))]
    response <- eval(formula[[2L]], fenv)
    n <- NROW(response)
    rows <- if (is.data.frame(data)) row.names(data) else names(response)
    if (is.null(rows) || length(rows) != n) rows <- as.character(seq_len(n))
    variables <- setNames(list(response), paste(deparse(formula[[2L]]), collapse = " "))
    offsets <- character()
    for (term in names(terms)) {
        node <- terms[[term]]
        if (term %in% c("0", "1", "-1")) next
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
    frame <- .lm.apply.na.action(frame, data, controls$na.action, fenv)
    for (i in seq_along(frame)) {
        if (is.factor(frame[[i]])) frame[[i]] <- droplevels(frame[[i]])
    }
    attr(frame, "terms") <- terms(formula)
    list(frame = frame, terms = terms, offsets = offsets, intercept = intercept)
}

.lm.apply.na.action <- function(frame, data, action, fenv) {
    if (is.null(action)) {
        action <- attr(data, "na.action")
        if (is.null(action) || mode(action) == "numeric") action <- getOption("na.action")
        if (is.null(action)) action <- na.fail
    } else {
        action <- eval(action, fenv)
    }
    if (is.null(action)) return(frame)
    if (is.character(action)) action <- get(action, envir = fenv, mode = "function")
    action(frame)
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
    w <- frame[["(weights)"]]
    if (!is.null(w)) w <- as.vector(w)
    if (!is.null(w) && !is.numeric(w)) stop("'weights' must be a numeric vector")
    off <- NULL
    for (key in parsed$offsets)
        off <- if (is.null(off)) frame[[key]] else off + frame[[key]]
    design_terms <- parsed$terms[!(names(parsed$terms) %in% c(parsed$offsets, "0", "1", "-1"))]
    design <- .design.build(design_terms, NULL, nrow(frame),
                            variables = frame, intercept = parsed$intercept)
    X <- design$X
    cnames <- design$cnames
    colnames(X) <- cnames
    attr(X, "assign") <- design$assign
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
    fit$aliased <- if (is.matrix(fit$coefficients)) is.na(fit$coefficients[, 1L]) else is.na(fit$coefficients)
    # Existing model methods use the fitted response even when y was omitted.
    fit$y <- response
    if (model) fit$model <- frame
    if (x) fit$x <- X
    if (!qr) fit$qr <- NULL
    class(fit) <- if (mlm) c("mlm", "lm") else "lm"
    fit
}

# GNU's predict.lm exactly — the design rebuilding through newdata
# exactly as the model.matrix lattice arranges, coefficients multiplying
# through the kept arrangement exactly as the fitting lattice stored
# them.
predict.lm <- function(object, newdata, ...) {
    if (missing(newdata)) return(object$fitted.values)
    formula <- object$formula
    if (is.null(formula)) return(object$fitted.values)
    fenv <- .lm.data.env(attr(formula, ".Environment"), newdata)
    rhs <- formula[[3]]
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
    as.vector(Xn[, keep, drop = FALSE] %*% beta[keep])
}

