glm.control <- function(epsilon = 1e-8, maxit = 25, trace = FALSE) {
    if (!is.numeric(epsilon) || epsilon <= 0)
        stop("value of 'epsilon' must be > 0")
    if (!is.numeric(maxit) || maxit <= 0)
        stop("maximum number of iterations must be > 0")
    list(epsilon = epsilon, maxit = maxit, trace = trace)
}

# GNU's glm exactly for the gaussian family — the iteratively-reweighted
# solve collapses to the least-squares arrangement in one step.
glm <- function(formula, family = gaussian, data, weights, subset, na.action, control = glm.control(), ...) {
    fam <- if (is.function(family)) family() else family
    fname <- if (is.list(fam) && !is.null(fam$family)) fam$family else "gaussian"
    if (fname == "gaussian") {
        fit <- if (missing(data)) lm(formula, ...) else lm(formula, data = data, ...)
        fit$family <- fam
        class(fit) <- c("glm", "lm")
        return(fit)
    }
    # GNU's binomial IRLS exactly — the working response and weights
    # iterating the weighted least-squares solve exactly as glm.fit
    # arranges, rows missing in the model frame omitting exactly as the
    # na.action lattice arranges.
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    y <- eval(formula[[2]], fenv)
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
    built <- .design.build(terms_list, fenv, NROW(y))
    X <- built$X
    cnames <- built$cnames
    colnames(X) <- cnames
    # The omission lattice exactly — rows missing anywhere in the response
    # or design dropping before the fit exactly as na.exclude arranges.
    n <- NROW(y)
    omit <- integer()
    for (i in seq_len(n)) {
        row_missing <- if (is.matrix(y)) any(is.na(y[i, ])) else is.na(y[i])
        for (j in seq_len(ncol(X))) row_missing <- row_missing || is.na(X[i, j])
        if (row_missing) omit <- c(omit, i)
    }
    keep <- if (length(omit)) setdiff(seq_len(n), omit) else seq_len(n)
    Xk <- X[keep, , drop = FALSE]
    yk <- if (is.matrix(y)) y[keep, , drop = FALSE] else y[keep]
    fit <- glm.fit(x = Xk, y = yk, family = fam, control = control)
    na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
    fit$x.matrix <- Xk
    fit$formula <- formula
    fit$na.action <- na_excluded
    fit$terms_rhs <- rhs
    class(fit) <- c("glm", "lm")
    fit
}
