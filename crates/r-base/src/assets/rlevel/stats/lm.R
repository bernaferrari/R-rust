# GNU's lm exactly — the formula evaluation through the captured
# environment with the plus-tree decomposition of the predictor lattice.
# The scalar and multiple-response numerical cores consume lm.fit's pivoted
# Householder QR arrangement rather than forming normal equations.
# GNU's term evaluation environment exactly — the data frame's columns
# bind in a child of the formula environment exactly as model.frame
# arranges.
.lm.data.env <- function(fenv, data) {
    if (missing(data) || is.null(data)) return(fenv)
    ee <- new.env(parent = fenv)
    for (nm in names(data)) assign(nm, data[[nm]], envir = ee)
    ee
}

lm <- function(formula, data, ...) {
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
    n <- NROW(y)
    built <- .design.build(terms_list, fenv, n)
    X <- built$X
    cnames <- built$cnames
    colnames(X) <- cnames
    if (is.matrix(y) && ncol(y) > 1) {
        keep_rows <- which(complete.cases(X, y))
        Xf <- X[keep_rows, , drop = FALSE]
        yf <- y[keep_rows, , drop = FALSE]
        fit0 <- lm.fit(Xf, yf)
        qfit <- fit0$qr
        beta <- fit0$coefficients
        fittedv <- fit0$fitted.values
        res <- fit0$residuals
        eff <- fit0$effects
        p <- fit0$rank
        ynames <- colnames(y)
        rownames(beta) <- cnames
        if (!is.null(ynames)) colnames(beta) <- ynames
        rowpos <- as.character(keep_rows)
        rownames(fittedv) <- rowpos
        if (!is.null(ynames)) colnames(fittedv) <- ynames
        rownames(res) <- rowpos
        if (!is.null(ynames)) colnames(res) <- ynames
        effnames <- c(colnames(Xf)[qfit$pivot[seq_len(qfit$rank)]],
                      rep.int("", nrow(Xf) - qfit$rank))
        rownames(eff) <- effnames
        if (!is.null(ynames)) colnames(eff) <- ynames
        aliased_vec <- is.na(beta[, 1])
        names(aliased_vec) <- cnames
        omit <- setdiff(seq_len(n), keep_rows)
        na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
        return(structure(list(coefficients = beta, residuals = res, fitted.values = fittedv,
                       rank = p, df.residual = nrow(yf) - p, terms = terms(formula), x.matrix = X,
                       aliased = aliased_vec, call = match.call(), formula = formula,
                       na.action = na_excluded, y = yf,
                       qr = qfit, effects = eff, assign = built$assign),
                  class = c("mlm", "lm")))
    }
    if (is.matrix(y)) y <- as.vector(y)
    # GNU's omission lattice exactly — rows missing anywhere in the response
    # or design drop before the fit exactly as na.exclude arranges; the
    # na.action lattice carries the omitted positions for the naresid
    # padding exactly as the exclude class arranges.
    omit <- integer()
    for (i in seq_len(n)) {
        row_missing <- is.na(y[i])
        for (j in seq_len(ncol(X))) row_missing <- row_missing || is.na(X[i, j])
        if (row_missing) omit <- c(omit, i)
    }
    keep_rows <- if (length(omit)) setdiff(seq_len(n), omit) else seq_len(n)
    Xf <- X[keep_rows, , drop = FALSE]
    yf <- y[keep_rows]
    # dqrdc2's limited-deficiency pivoting, not a normal-equations keep-scan,
    # determines rank and aliasing after row omission exactly as lm.fit
    # arranges. qr.coef already inverse-pivots and NA-pads the coefficients.
    fit0 <- lm.fit(Xf, yf)
    beta <- fit0$coefficients
    fittedv <- fit0$fitted.values
    res <- fit0$residuals
    # GNU's rowname lattice exactly — the fit measures carry the model
    # frame's row positions exactly as the default rownames arrange.
    names(fittedv) <- as.character(keep_rows)
    names(res) <- as.character(keep_rows)
    p <- fit0$rank
    aliased <- is.na(beta)
    aliased_vec <- aliased
    names(aliased_vec) <- cnames
    na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
    qfit <- fit0$qr
    eff <- fit0$effects
    structure(list(coefficients = beta, residuals = res, fitted.values = fittedv,
                   rank = p, df.residual = length(yf) - p, terms = terms(formula), x.matrix = X,
                   aliased = aliased_vec, call = match.call(), formula = formula,
                   na.action = na_excluded, y = yf,
                   qr = qfit, effects = eff, assign = built$assign),
              class = "lm")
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

