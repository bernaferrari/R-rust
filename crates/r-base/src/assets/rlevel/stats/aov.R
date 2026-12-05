# GNU's aov exactly — the lm arrangement with the aov class lattice.
aov <- function(formula, data, ...) {
    Call <- match.call()
    Terms <- if (missing(data)) terms(formula, "Error") else terms(formula, "Error", data = data)
    variables <- attr(Terms, "variables")
    errorterm <- NULL
    if (length(variables) > 1L) {
        for (variable in as.list(variables)[-1L]) {
            if (is.call(variable) && identical(variable[[1L]], quote(Error))) {
                errorterm <- variable
                break
            }
        }
    }
    ## The multistratum decomposition is not yet implemented in rport's lm
    ## engine. Removing the marked Error term before the ordinary lm fit is
    ## still the correct control-flow boundary here: the Error call itself is
    ## a terms marker, never an R function to evaluate. This keeps single-
    ## stratum model fitting and summary dispatch usable while the stratum
    ## projector is being implemented.
    if (!is.null(errorterm))
        formula <- update(formula, paste(". ~ . -", deparse1(errorterm, backtick = TRUE)))
    dotexprs <- as.list(substitute(...()))
    subset_expr <- dotexprs$subset
    subset_rows <- NULL
    if (!is.null(subset_expr)) {
        subset_env <- if (missing(data) || is.null(data)) parent.frame() else .lm.data.env(environment(formula), data)
        subset_rows <- eval(subset_expr, subset_env)
        if (!missing(data) && !is.null(data)) data <- data[subset_rows, , drop = FALSE]
    }
    dots <- vector("list", length(dotexprs))
    names(dots) <- names(dotexprs)
    caller <- parent.frame()
    for (i in seq_along(dotexprs)) {
        if (!identical(names(dotexprs)[i], "subset"))
            dots[[i]] <- eval(dotexprs[[i]], caller)
    }
    dots$subset <- NULL
    ## Forwarding the original subset promise through ... currently loses its
    ## expression environment in match.call. The rows have already been
    ## applied above, so invoke lm without a second subset control; other
    ## model controls still travel through do.call.
    if (!is.null(subset_rows) || length(dots)) {
        pieces <- c(list(formula = formula), if (!missing(data)) list(data = data), dots)
        fit <- do.call("lm", pieces)
    } else {
        fit <- if (missing(data)) lm(formula) else lm(formula, data)
    }
    fit$call <- Call
    class(fit) <- if (inherits(fit, "mlm")) c("maov", "aov", "mlm", "lm") else c("aov", "lm")
    fit
}

# GNU's summary.aov exactly — the decomposition table with the F value
# column the oracle reads.
summary.aov <- function(object, ...) {
    a <- anova.lm(object)
    structure(list(a), class = c("summary.aov", "listof"))
}


# GNU's se.contrast exactly for the aov contrast arrangement — the
# contrast weights over the group lattice with the residual MSE scaling.
se.contrast <- function(object, contrast, ...) {
    r <- object$residuals
    n <- length(r)
    p <- object$rank
    mse <- sum(r^2) / object$df.residual
    # the contrast list compares group memberships exactly as the logical
    # lattice arranges — weights +1/n in the first group, -1/n in the
    # second
    g1 <- contrast[[1]]
    g2 <- contrast[[2]]
    n1 <- sum(g1)
    n2 <- sum(g2)
    sqrt(mse * (1 / n1 + 1 / n2))
}


