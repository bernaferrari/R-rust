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
    if (!is.null(data) && !is.data.frame(data) && !is.environment(data) &&
        !is.null(attr(data, "class"))) {
        data <- as.data.frame(data)
    }
    fenv <- .lm.data.env(environment(formula), data)
    ## GNU's arrangement exactly — the terms lattice decides the variable
    ## set, interaction constituents arriving through the bit expansion
    ## exactly as C_termsform arranges.  The frame columns are the terms
    ## variables in install order: the response first, then the right-hand
    ## variables exactly as the variables attribute arranges.
    model_terms <- terms(formula, data = data)
    tvars <- attr(model_terms, "variables")
    response <- eval(formula[[2L]], fenv)
    n <- NROW(response)
    rows <- if (is.data.frame(data)) .row_names_info(data, 0L) else names(response)
    if (is.null(rows) || (!is.data.frame(data) && length(rows) != n)) rows <- seq_len(n)
    variables <- setNames(list(response), paste(deparse(formula[[2L]]), collapse = " "))
    offsets <- character()
    term_nodes <- list()
    if (length(tvars) > 2L) {
        for (i in seq.int(3L, length(tvars))) {
            node <- tvars[[i]]
            term <- paste(deparse(node), collapse = " ")
            value <- eval(node, fenv)
            if (NROW(value) != n) stop("variable lengths differ (found for '", term, "')")
            if (is.call(node) && identical(node[[1L]], quote(offset))) {
                offsets <- c(offsets, term)
            }
            variables[term] <- list(value)
            term_nodes[[term]] <- node
        }
    }

    ## GNU model.frame.default resolves makepredictcall on the original,
    ## unsubset variables before subsetting or na.action.  Matrix-valued
    ## terms such as ns() lose their custom attributes when the frame rows
    ## are subset, so doing this after row selection would recompute knots
    ## on the subset instead of retaining the training knots.
    predvars <- attr(model_terms, "variables")
    for (i in seq_along(variables)) {
        if (i + 1L <= length(tvars))
            predvars[[i + 1L]] <- makepredictcall(variables[[i]], tvars[[i + 1L]])
    }
    attr(model_terms, "predvars") <- predvars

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
    ## GNU's model.frame arrangement stamps post-na.action storage classes
    ## onto the terms object carried by the frame; drop1/update/predict all
    ## read that lattice rather than the original dot-containing call formula.
    class_names <- names(frame)
    class_values <- vapply(frame, .MFclass, "")
    names(class_values) <- class_names
    attr(model_terms, "dataClasses") <- class_values
    attr(frame, "terms") <- model_terms
    list(frame = frame, terms = term_nodes, offsets = offsets,
         intercept = as.logical(attr(model_terms, "intercept")))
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
    ## GNU's arrangement exactly — the design matrix builds through the
    ## terms object and the model frame exactly as model.matrix arranges,
    ## contrasts and interaction columns following the C_modelmatrix
    ## lattice rather than the additive term walk.
    frame <- parsed$frame
    mt <- attr(frame, "terms")
    X <- model.matrix(mt, frame)
    rownames(X) <- row.names(frame)
    list(X = X, terms = parsed$terms)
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

    response <- model.response(frame, "numeric")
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
    ## GNU's xlevels lattice exactly — the fitted factor levels read off
    ## the model frame through .getXlevels exactly as the arrangement.
    fit$xlevels <- .getXlevels(attr(frame, "terms"), frame)
    fit$contrasts <- attr(X, "contrasts")
    fit$aliased <- if (is.matrix(fit$coefficients)) is.na(fit$coefficients[, 1L]) else is.na(fit$coefficients)
    # Existing model methods use the fitted response even when y was omitted.
    fit$y <- response
    if (model) fit$model <- frame
    if (x) fit$x <- X
    if (!qr) fit$qr <- NULL
    class(fit) <- if (mlm) c("mlm", "lm") else "lm"
    fit
}

## GNU's predict.lm exactly — the response and terms prediction lattice
## as stats/R/lm.R arranges, the rank-deficiency/estimability machinery
## and the interval construction riding the fitted QR exactly as the
## arrangement arranges.
predict.lm <-
    function(object, newdata, se.fit = FALSE, scale = NULL, df = Inf,
	     interval = c("none", "confidence", "prediction"),
	     level = .95,  type = c("response", "terms"),
	     terms = NULL, na.action = na.pass, pred.var = res.var/weights,
	     weights = 1,
             rankdeficient = c("warnif", "simple", "non-estim", "NA", "NAwarn"),
             tol = 1e-6, verbose = FALSE,
             ...)
{
    tt <- terms(object)
    if(!inherits(object, "lm"))
	warning("calling predict.lm(<fake-lm-object>) ...")
    type <- match.arg(type)
    missRdef <- missing(rankdeficient)
    rankdeficient <- match.arg(rankdeficient)
    noData <- (missing(newdata) || is.null(newdata))
    if(noData) {
	mm <- X <- model.matrix(object)
	mmDone <- TRUE
	offset <- object$offset
    }
    else {
        Terms <- delete.response(tt)
        m <- model.frame(Terms, newdata, na.action = na.action,
                         xlev = object$xlevels)
        if(!is.null(cl <- attr(Terms, "dataClasses"))) .checkMFClasses(cl, m)
        X <- model.matrix(Terms, m, contrasts.arg = object$contrasts)
        if(type != "terms") {
           offset <- model.offset(m)
           if(!is.null(addO <- object$call$offset)) {
               addO <- eval(addO, newdata, environment(tt))
               offset <- if(length(offset)) offset + addO else addO
           }
        }
        mmDone <- FALSE
    }
    n <- length(object$residuals) # NROW(qr(object)$qr)
    p <- object$rank
    p1 <- seq_len(p)
    piv <- if(p) (qrX <- qr.lm(object))$pivot[p1]
    hasNonest <- (p < ncol(X) && !noData)
    nonest <- integer(0L)
### NB: Q[p1,] %*% X[,piv] = R[p1,p1]
    if(hasNonest) {
      msg1 <- gettext("prediction from rank-deficient fit")
      if(rankdeficient == "simple") {
        warning(gettextf('%s; consider predict(., rankdeficient="NA")', msg1), domain=NA)
      } else { # rankdeficient more than "simple"
        if(verbose) message("lower-rank qr: determining non-estimable cases")
        stopifnot(is.numeric(tol), tol > 0)
        if(!p) qrX <- qr.lm(object)
        tR <- t(qr.R(qrX))
        pp <- nrow(tR)
        if(verbose) cat(sprintf("  n=%d, p=%d < ncol(X)=%d; ncol(tR)=%d <?< pp=%d (=?= n)\n",
                                n, p, ncol(X), ncol(tR), pp))
        if (ncol(tR) < pp) { # Add extra zero cols if needed
            tR <- cbind(tR, matrix(0, nrow = pp, ncol = pp - ncol(tR)))
            if(verbose)
                cat(sprintf("    new tR: ncol(tR)=%d =!?= %d = pp = nrow(tR)\n", ncol(tR),pp))
        }
        ## Pad diagonal with ones
        d <- c(pp,pp) ; tR[.row(d) > p  &  .row(d) == .col(d)] <- 1
        ## Null basis is last pp-p cols of Q in QR decomposition of tR
        nbasis <- qr.Q(qr.default(tR))[, (p+1L):pp, drop = FALSE]
        ## Determine estimability; nbasis is orthonormal :
        ## *remember* rows are in qrX$pivot order; we use ALL columns of X, not just p of them
        Xb <- X[, qrX$pivot] %*% nbasis
        ## simple vector norm.  norm() breaks if there are NAs
        norm2 <- function(x) sqrt(sum(x*x))
        Xb.norm <- apply(Xb, 1L, norm2) # = ||N'k||
        X.norm  <- apply(X , 1L, norm2) # = ||k'k||
        ## Find indices of non-estimable cases;  estimable <==> "Xb is basically 0"
        nonest <- which(tol * X.norm <= Xb.norm)
        if(rankdeficient == "warnif" && length(nonest))# warn only if there's a case
            warning(gettextf('%s; attr(*, "non-estim") has doubtful cases', msg1), domain=NA)
                   ## newdata[i, ] is doubtful for indices in attr(*, "non-estim")
      }
    } # otherwise everything is estimable

    beta <- object$coefficients
    if(type != "terms") { # type == "terms" re-computes {predictor, ip}
        predictor <- drop(X[, piv, drop = FALSE] %*% beta[piv])
        if (!is.null(offset))
            predictor <- predictor + offset
        if(startsWith(rankdeficient, "NA") && length(nonest)) {
            predictor[nonest] <- NA
            if(rankdeficient == "NAwarn")
                warning(gettextf("%s: NAs produced for non-estimable cases", msg1), domain=NA)
        }
        else if(rankdeficient == "non-estim" || (hasNonest && length(nonest)))
            attr(predictor, "non-estim") <- nonest
    }
    interval <- match.arg(interval)
    if (interval == "prediction") {
        if (missing(newdata))
            warning("predictions on current data refer to _future_ responses\n")
        if (missing(newdata) && missing(weights)) {
            w <-  weights.default(object)
            if (!is.null(w)) {
                weights <- w
                warning("assuming prediction variance inversely proportional to weights used for fitting\n")
            }
        }
        if (!missing(newdata) && missing(weights) && !is.null(object$weights) && missing(pred.var))
            warning("Assuming constant prediction variance even though model fit is weighted\n")
        if (inherits(weights, "formula")){
            if (length(weights) != 2L)
                stop("'weights' as formula should be one-sided")
            d <- if(noData) model.frame(object) else newdata
            weights <- eval(weights[[2L]], d, environment(weights))
        }
    }

    if(se.fit || interval != "none") {
        ## w is needed for interval = "confidence"
        w <- object$weights
	res.var <-
	    if (is.null(scale)) {
		r <- object$residuals
		rss <- sum(if(is.null(w)) r^2 else r^2 * w)
		df <- object$df.residual
		rss/df
	    } else scale^2
	if(type != "terms") {
            if(p > 0) {
                XRinv <-
                    if(missing(newdata) && is.null(w))
                        qr.Q(qrX)[, p1, drop = FALSE]
                    else
                        X[, piv] %*% qr.solve(qr.R(qrX)[p1, p1])

                ip <- drop(XRinv^2 %*% rep(res.var, p))
            } else ip <- rep(0, n)
	}
    }

    if (type == "terms") { ## type == "terms" ------ re-compute {predictor, ip} from scratch
	if(!mmDone) {
            mm <- model.matrix(object)
            mmDone <- TRUE
        }
	aa <- attr(mm, "assign")
	ll <- attr(tt, "term.labels")
	hasintercept <- attr(tt, "intercept") > 0L
	if (hasintercept) ll <- c("(Intercept)", ll)
	aaa <- factor(aa, labels = ll)
	asgn <- split(order(aa), aaa)
	if (hasintercept) {
	    asgn$"(Intercept)" <- NULL
	    avx <- colMeans(mm)
	    termsconst <- sum(avx[piv] * beta[piv])
	}
	nterms <- length(asgn)
        if(nterms > 0) {
            predictor <- matrix(ncol = nterms, nrow = NROW(X))
            dimnames(predictor) <- list(rownames(X), names(asgn))

            if (se.fit || interval != "none") {
                ip <- predictor
                Rinv <- qr.solve(qr.R(qr.lm(object))[p1, p1])
            }
            if(hasintercept)
                X <- sweep(X, 2L, avx, check.margin=FALSE)
            unpiv <- rep.int(0L, NCOL(X))
            unpiv[piv] <- p1
            ## Predicted values will be set to 0 for any term that
            ## corresponds to columns of the X-matrix that are
            ## completely aliased with earlier columns.
            for (i in seq.int(1L, nterms, length.out = nterms)) {
                iipiv <- asgn[[i]]      # Columns of X, ith term
                ii <- unpiv[iipiv]      # Corresponding rows of Rinv
                iipiv[ii == 0L] <- 0L
                predictor[, i] <-
                    if(any(iipiv > 0L)) X[, iipiv, drop = FALSE] %*% beta[iipiv]
                    else 0
                if (se.fit || interval != "none")
                    ip[, i] <-
                        if(any(iipiv > 0L))
                            as.matrix(X[, iipiv, drop = FALSE] %*%
                                      Rinv[ii, , drop = FALSE])^2 %*% rep.int(res.var, p)
                        else 0
            }
            if (!is.null(terms)) {
                predictor <- predictor[, terms, drop = FALSE]
                if (se.fit)
                    ip <- ip[, terms, drop = FALSE]
            }
        } else {                        # no terms
            predictor <- ip <- matrix(0, n, 0L)
        }
	attr(predictor, 'constant') <- if (hasintercept) termsconst else 0
    } ## type == "terms"

### Now construct elements of the list that will be returned

    if(interval != "none") {
	tfrac <- qt((1 - level)/2, df)
	hwid <- tfrac * switch(interval,
			       confidence = sqrt(ip),
			       prediction = sqrt(ip+pred.var)
			       )
	if(type != "terms") {
	    predictor <- cbind(predictor, predictor + hwid %o% c(1, -1))
	    colnames(predictor) <- c("fit", "lwr", "upr")
	} else {
            if (!is.null(terms)) hwid <- hwid[, terms, drop = FALSE]
	    lwr <- predictor + hwid
	    upr <- predictor - hwid
	}
    }
    if(se.fit || interval != "none") {
        se <- sqrt(ip)
	if(type == "terms" && !is.null(terms) && !se.fit)
	    se <- se[, terms, drop = FALSE]
    }
    if(missing(newdata) && !is.null(na.act <- object$na.action)) {
	predictor <- napredict(na.act, predictor)
	if(se.fit) se <- napredict(na.act, se)
    }
    if(type == "terms" && interval != "none") {
	if(missing(newdata) && !is.null(na.act)) {
	    lwr <- napredict(na.act, lwr)
	    upr <- napredict(na.act, upr)
	}
	list(fit = predictor, se.fit = se, lwr = lwr, upr = upr,
	     df = df, residual.scale = sqrt(res.var))
    } else if (se.fit)
	list(fit = predictor, se.fit = se,
	     df = df, residual.scale = sqrt(res.var))
    else predictor
} ## {predict.lm}
