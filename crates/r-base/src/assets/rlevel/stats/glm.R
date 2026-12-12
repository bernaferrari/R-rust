glm.control <- function(epsilon = 1e-8, maxit = 25, trace = FALSE) {
    if (!is.numeric(epsilon) || epsilon <= 0)
        stop("value of 'epsilon' must be > 0")
    if (!is.numeric(maxit) || maxit <= 0)
        stop("maximum number of iterations must be > 0")
    list(epsilon = epsilon, maxit = maxit, trace = trace)
}

# Model variables, row selection, weights, and offsets share the lm frame.
glm <- function(formula, family = gaussian, data, weights, subset, na.action,
                start = NULL, etastart = NULL, mustart = NULL, offset,
                control = glm.control(), model = TRUE, method = "glm.fit",
                x = FALSE, y = TRUE, singular.ok = TRUE, contrasts = NULL, ...) {
    call <- match.call()
    if (is.character(family)) family <- get(family, mode = "function", envir = parent.frame())
    if (is.function(family)) family <- family()
    if (is.null(family$family) || !is.function(family$linkinv)) stop("'family' not recognized")
    data <- if (missing(data)) NULL else data
    parsed <- .lm.model.frame(formula, data, as.list(call))
    frame <- parsed$frame
    if (identical(method, "model.frame")) return(frame)
    if (!identical(method, "glm.fit")) stop("custom glm fitting methods are not supported")
    if (!is.null(contrasts)) stop("custom contrasts are not supported in glm")
    if (...length()) stop("additional glm options are not supported")
    response <- frame[[1L]]
    rows <- row.names(frame)
    if (is.matrix(response)) rownames(response) <- rows else names(response) <- rows
    X <- .lm.design(parsed)$X
    w <- .lm.weights(frame)
    off <- .lm.offset(frame, parsed$offsets)
    n <- NROW(response)
    fit <- glm.fit(X, response,
                   weights = if (is.null(w)) rep.int(1, n) else w,
                   start = start, etastart = etastart, mustart = mustart,
                   offset = if (is.null(off)) rep.int(0, n) else off,
                   family = family, control = control, intercept = parsed$intercept,
                   singular.ok = singular.ok)
    fit$x.matrix <- X
    fit$formula <- formula
    fit$call <- call
    fit$terms <- attr(frame, "terms")
    fit$na.action <- attr(frame, "na.action")
    fit$offset <- off
    fit$terms_rhs <- formula[[3L]]
    fit$data <- data
    fit$control <- control
    fit$method <- method
    fit$contrasts <- attr(X, "contrasts")
    fit$xlevels <- .getXlevels(fit$terms, frame)
    if (model) fit$model <- frame
    if (x) fit$x <- X
    if (!y) fit$y <- NULL
    class(fit) <- c("glm", "lm")
    fit
}
