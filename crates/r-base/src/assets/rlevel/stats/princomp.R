# GNU's princomp generic, formula/default methods, and predict.princomp.
princomp <- function(x, ...) UseMethod("princomp")

princomp.formula <- function(formula, data = NULL, subset, na.action, ...) {
    mt <- terms(formula, data = data)
    if (attr(mt, "response") > 0L)
        stop("response not allowed in formula")
    attr(mt, "intercept") <- 0L
    cl <- match.call()
    mf <- match.call(expand.dots = FALSE)
    mf$... <- NULL
    mf[[1L]] <- quote(stats::model.frame)
    mf <- eval.parent(mf)
    if (.check_vars_numeric(mf))
        stop("PCA applies only to numerical variables")
    na.act <- attr(mf, "na.action")
    mt <- attr(mf, "terms")
    attr(mt, "intercept") <- 0L
    x <- model.matrix(mt, mf)
    res <- princomp.default(x, ...)
    cl[[1L]] <- as.name("princomp")
    res$call <- cl
    if (!is.null(na.act)) {
        res$na.action <- na.act
        if (!is.null(sc <- res$scores))
            res$scores <- napredict(na.act, sc)
    }
    res
}

princomp.default <- function(x, cor = FALSE, scores = TRUE, covmat = NULL,
                             subset = rep_len(TRUE, nrow(as.matrix(x))),
                             fix_sign = TRUE, ...) {
    chkDots(...)
    cl <- match.call()
    cl[[1L]] <- as.name("princomp")
    z <- if (!missing(x)) as.matrix(x)[subset, , drop = FALSE]
    if (is.list(covmat)) {
        if (any(is.na(match(c("cov", "n.obs"), names(covmat)))))
            stop("'covmat' is not a valid covariance list")
        cv <- covmat$cov
        n.obs <- covmat$n.obs
        cen <- covmat$center
    } else if (is.matrix(covmat)) {
        if (!missing(x))
            warning("both 'x' and 'covmat' were supplied: 'x' will be ignored")
        cv <- covmat
        n.obs <- NA
        cen <- NULL
    } else if (is.null(covmat)) {
        dn <- dim(z)
        if (dn[1L] < dn[2L])
            stop("'princomp' can only be used with more units than variables")
        covmat <- cov.wt(z)
        n.obs <- covmat$n.obs
        cv <- covmat$cov * (1 - 1 / n.obs)
        cen <- covmat$center
    } else {
        stop("'covmat' is of unknown type")
    }
    if (!is.numeric(cv)) stop("PCA applies only to numerical variables")
    if (cor) {
        sds <- sqrt(diag(cv))
        if (any(sds == 0))
            stop("cannot use 'cor = TRUE' with a constant variable")
        cv <- cv / (sds %o% sds)
    }
    edc <- eigen(cv, symmetric = TRUE)
    ev <- edc$values
    if (any(neg <- ev < 0)) {
        if (any(ev[neg] < -9 * .Machine$double.eps * ev[1L]))
            stop("covariance matrix is not non-negative definite")
        else ev[neg] <- 0
    }
    cn <- paste0("Comp.", 1L:ncol(cv))
    names(ev) <- cn
    dimnames(edc$vectors) <- if (missing(x)) list(dimnames(cv)[[2L]], cn) else list(dimnames(x)[[2L]], cn)
    sdev <- sqrt(ev)
    sc <- setNames(if (cor) sds else rep.int(1, ncol(cv)), colnames(cv))
    fix <- if (fix_sign) {
        function(A) {
            mysign <- function(x) ifelse(x < 0, -1, 1)
            A[] <- apply(A, 2L, function(x) x * mysign(x[1L]))
            A
        }
    } else identity
    ev_vecs <- fix(edc$vectors)
    scr <- if (scores && !missing(x) && !is.null(cen)) {
        scale(z, center = cen, scale = sc) %*% ev_vecs
    } else NULL
    if (is.null(cen)) cen <- rep(NA_real_, nrow(cv))
    edc <- list(sdev = sdev,
                loadings = structure(ev_vecs, class = "loadings"),
                center = cen, scale = sc, n.obs = n.obs,
                scores = scr, call = cl)
    class(edc) <- "princomp"
    edc
}

predict.princomp <- function(object, newdata, ...) {
    if (missing(newdata)) return(object$scores)
    if (length(dim(newdata)) != 2L)
        stop("'newdata' must be a matrix or data frame")
    p <- NCOL(object$loadings)
    nm <- rownames(object$loadings)
    if (!is.null(nm)) {
        if (!all(nm %in% colnames(newdata)))
            stop("'newdata' does not have named columns matching one or more of the original columns")
        newdata <- newdata[, nm, drop = FALSE]
    } else {
        if (NCOL(newdata) != p)
            stop("'newdata' does not have the correct number of columns")
    }
    scale(as.matrix(newdata), object$center, object$scale) %*% object$loadings
}


