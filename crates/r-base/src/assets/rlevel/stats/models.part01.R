# Build the design for additive numeric terms and unordered treatment contrasts.
.design.build <- function(terms_list, fenv, n, variables = NULL, intercept = TRUE) {
    X <- if (intercept) matrix(1, n, 1L) else matrix(numeric(), n, 0L)
    cnames <- if (intercept) "(Intercept)" else character()
    assign_vec <- if (intercept) 0L else integer()
    term_index <- 0L
    full_factor <- !intercept
    for (tm in terms_list) {
        txt <- paste(deparse(tm), collapse = " ")
        if (txt == "1") next
        term_index <- term_index + 1
        v <- if (is.null(variables)) eval(tm, fenv) else variables[[txt]]
        if (NROW(v) != n) stop("variable lengths differ (found for '", txt, "')")
        if (is.character(v)) v <- factor(v)
        if (is.logical(v) && !is.matrix(v)) v <- factor(v, levels = c(FALSE, TRUE))
        if (is.ordered(v)) stop("ordered factor contrasts are not supported")
        if (is.factor(v)) {
            # GNU's treatment contrasts exactly — the baseline first level
            # with one dummy column per remaining level
            lv <- levels(v)
            codes <- as.integer(v)
            if (length(lv) < 2L)
                stop("contrasts can be applied only to factors with 2 or more levels")
            first_level <- if (full_factor) 1L else 2L
            full_factor <- FALSE
            for (li in seq.int(first_level, length(lv))) {
                X <- cbind(X, as.numeric(codes == li))
                cnames <- c(cnames, paste0(txt, lv[li]))
                assign_vec <- c(assign_vec, term_index)
            }
        } else if (is.matrix(v)) {
            labels <- colnames(v)
            if (is.null(labels)) labels <- seq_len(ncol(v))
            X <- cbind(X, v)
            cnames <- c(cnames, paste0(txt, labels))
            assign_vec <- c(assign_vec, rep.int(term_index, ncol(v)))
        } else {
            X <- cbind(X, as.numeric(v))
            cnames <- c(cnames, txt)
            assign_vec <- c(assign_vec, term_index)
        }
    }
    list(X = X, cnames = cnames, assign = assign_vec)
}

# GNU's model.matrix generic exactly — methods dispatch before the
# formula/design fallback, so lm objects reuse their fitted x lattice.
model.matrix <- function(object, ...) UseMethod("model.matrix")

## GNU's C_modelmatrix exactly — an R-level port of the design-matrix
## construction in src/library/stats/src/model.c.  The terms object's
## factor pattern drives everything: entries of 1 encode by contrasts,
## entries of 2 by dummy indicators, and the no-intercept scan bumps the
## first factor found exactly as the C arrangement arranges.  Within a
## term the first variable's columns cycle fastest, interactions multiply
## constituent columns pairwise in that order, and column names assemble
## through the same indx decomposition the C naming loop arranges.
.mm.build <- function(t, data) {
    intrcept <- as.logical(attr(t, "intercept"))[1L]
    if (is.na(intrcept)) intrcept <- FALSE
    risponse <- as.logical(attr(t, "response"))[1L]
    if (is.na(risponse)) risponse <- FALSE

    factors <- attr(t, "factors")
    if (length(factors) == 0L) {
        nVar <- 1L
        nterms <- 0L
    } else {
        if (!is.integer(factors) || !is.matrix(factors))
            stop("invalid 'terms' argument")
        nVar <- nrow(factors)
        nterms <- ncol(factors)
        if (!length(dimnames(factors)) ||
            (nVar > intrcept && !is.character(rownames(factors))))
            stop("invalid 'terms' argument")
    }
    vnames <- if (length(factors) > 0L) rownames(factors) else character(0)

    if (typeof(data) != "list" || length(data) < nVar)
        stop("invalid model frame")
    vars <- unclass(data)
    n <- NROW(vars[[1L]])
    rnames <- attr(data, "row.names", exact = TRUE)

    ## Variable classification exactly as the C scan arranges — ordered
    ## and unordered factors carry their level counts, logicals code as
    ## two-level arrangements, numerics carry their column counts.
    nlevs <- integer(nVar)
    ordered <- logical(nVar)
    columns <- integer(nVar)
    variable <- vector("list", nVar)
    for (i in seq_len(nVar)) {
        var_i <- vars[[i]]
        ## model.c inspects numeric storage without dispatching is.numeric
        ## or as.double on classed predictors. Preserve matrix dimensions.
        if (is.object(var_i) && !is.factor(var_i) &&
            typeof(var_i) %in% c("integer", "double"))
            var_i <- unclass(var_i)
        if (NROW(var_i) != n)
            stop(gettextf("variable lengths differ (found for variable %d)", i - 1L), domain = NA)
        variable[[i]] <- var_i
        if (is.ordered(var_i)) {
            ordered[i] <- TRUE
            nlevs[i] <- nlevels(var_i)
            if (nlevs[i] < 1L)
                stop(gettextf("variable %d has no levels", i), domain = NA)
            columns[i] <- ncol(var_i) %||% 1L
        } else if (is.factor(var_i)) {
            nlevs[i] <- nlevels(var_i)
            if (nlevs[i] < 1L)
                stop(gettextf("variable %d has no levels", i), domain = NA)
            columns[i] <- ncol(var_i) %||% 1L
        } else if (is.logical(var_i)) {
            nlevs[i] <- 2L
            columns[i] <- ncol(var_i) %||% 1L
        } else {
            columns[i] <- ncol(var_i) %||% 1L
        }
    }

    ## The no-intercept scan exactly — the first factor found in the
    ## term-by-term variable-by-variable walk bumps its pattern entry to
    ## the dummy coding exactly as the C arrangement arranges.
    if (!intrcept && nterms > 0L) {
        done <- FALSE
        for (j in seq_len(nterms)) {
            if (done) break
            for (i in seq_len(nVar)) {
                if (risponse && i == 1L) next
                if (nlevs[i] > 1L && factors[i, j] > 0L) {
                    factors[i, j] <- 2L
                    done <- TRUE
                    break
                }
            }
        }
    }

    ## The contrast matrices exactly — contr1 encodes with the baseline
    ## dropped, contr2 the full indicator arrangement, each computed only
    ## when some term needs it exactly as the k-bit scan arranges.
    contr1 <- vector("list", nVar)
    contr2 <- vector("list", nVar)
    for (i in seq_len(nVar)) {
        if (nlevs[i]) {
            k <- 0L
            if (nterms > 0L) {
                for (j in seq_len(nterms)) {
                    if (factors[i, j] == 1L) k <- bitwOr(k, 1L)
                    else if (factors[i, j] == 2L) k <- bitwOr(k, 2L)
                }
            }
            if (bitwAnd(k, 1L)) contr1[[i]] <- contrasts(variable[[i]], TRUE)
            if (bitwAnd(k, 2L)) contr2[[i]] <- contrasts(variable[[i]], FALSE)
        }
    }

    ## The rhs-response arrangement exactly — a lone response term
    ## generates nothing and warns exactly as the C arrangement arranges.
    rhs_response <- -1L
    if (risponse && nterms > 0L) {
        for (j in seq_len(nterms)) {
            if (factors[1L, j]) {
                k <- 0L
                for (i in seq_len(nVar)) k <- k + (factors[i, j] > 0L)
                if (k == 1L) {
                    rhs_response <- j
                    break
                }
            }
        }
    }

    count <- integer(nterms)
    nc <- if (intrcept) 1 else 0
    if (nterms > 0L) {
        for (j in seq_len(nterms)) {
            if (j == rhs_response) {
                warning("the response appeared on the right-hand side and was dropped",
                        domain = NA)
                count[j] <- 0L
                next
            }
            dk <- 1
            for (i in seq_len(nVar)) {
                if (factors[i, j]) {
                    if (nlevs[i]) {
                        cm <- if (factors[i, j] == 1L) contr1[[i]] else contr2[[i]]
                        dk <- dk * ncol(cm)
                    } else dk <- dk * columns[i]
                }
            }
            if (dk > 2147483647)
                stop(gettextf("term %d would require %.0g columns", j, dk), domain = NA)
            count[j] <- dk
            nc <- nc + dk
        }
    }
    if (nc > 2147483647)
        stop(gettextf("matrix would require %.0g columns", nc), domain = NA)

    assign_vec <- integer(nc)
    k <- 0L
    if (intrcept) {
        k <- 1L
        assign_vec[1L] <- 0L
    }
    if (nterms > 0L) {
        for (j in seq_len(nterms)) {
            if (count[j] <= 0L)
                warning(gettextf("problem with term %d in model.matrix: no columns are assigned",
                                 j), domain = NA)
            if (count[j] > 0L) {
                for (i in seq_len(count[j])) {
                    k <- k + 1L
                    assign_vec[k] <- j
                }
            }
        }
    }

    ## Column labels exactly as the C naming loop arranges — the column
    ## index decomposes variable by variable with the first variable's
    ## subscript cycling fastest.
    xnames <- character(nc)
    k <- 0L
    if (intrcept) {
        k <- 1L
        xnames[1L] <- "(Intercept)"
    }
    if (nterms > 0L) {
        for (j in seq_len(nterms)) {
            if (j == rhs_response) next
            if (count[j] > 0L) {
                for (kk in seq.int(0L, count[j] - 1L)) {
                    first <- TRUE
                    indx <- kk
                    buf <- ""
                    for (i in seq_len(nVar)) {
                        ll <- factors[i, j]
                        if (ll) {
                            var_i <- variable[[i]]
                            if (!first) buf <- paste0(buf, ":")
                            first <- FALSE
                            if (is.factor(var_i) || is.logical(var_i)) {
                                cm <- if (ll == 1L) contr1[[i]] else contr2[[i]]
                                x <- colnames(cm)
                                ll <- ncol(cm)
                                buf <- paste0(buf, vnames[i])
                                sub <- indx %% ll
                                if (is.null(x)) {
                                    buf <- paste0(buf, sub + 1L)
                                } else {
                                    buf <- paste0(buf, x[sub + 1L])
                                }
                            } else if (is.complex(var_i)) {
                                stop("complex variables are not currently allowed in model matrices")
                            } else if (is.numeric(var_i)) {
                                x <- colnames(var_i)
                                ll <- columns[i]
                                buf <- paste0(buf, vnames[i])
                                if (ll > 1L) {
                                    sub <- indx %% ll
                                    if (is.null(x)) {
                                        buf <- paste0(buf, sub + 1L)
                                    } else {
                                        buf <- paste0(buf, x[sub + 1L])
                                    }
                                }
                            } else {
                                stop(gettextf("variables of type '%s' are not allowed in model matrices",
                                              typeof(var_i)), domain = NA)
                            }
                            indx <- indx %/% ll
                        }
                    }
                    k <- k + 1L
                    xnames[k] <- buf
                }
            }
        }
    }

    ## The design matrix exactly — firstvariable columns establish each
    ## term, subsequent variables multiply in with the existing columns
    ## cycling fastest exactly as addfactor/addvar arrange.
    X <- matrix(0, n, nc)
    jstart <- if (intrcept) 2L else 1L   ## 1-based next free column
    if (intrcept) X[, 1L] <- 1
    colpos <- jstart
    if (nterms > 0L) {
        for (j in seq_len(nterms)) {
            if (j == rhs_response) next
            if (count[j] == 0L) next
            term_start <- colpos
            ncols_so_far <- 0L
            for (i in seq_len(nVar)) {
                if (columns[i] == 0L) next
                fik <- factors[i, j]
                if (fik) {
                    var_i <- variable[[i]]
                    if (nlevs[i] > 0L) {
                        cm <- if (fik == 1L) contr1[[i]] else contr2[[i]]
                        cm <- matrix(as.numeric(cm), nrow = nrow(cm), ncol = ncol(cm))
                        adj <- if (is.logical(var_i)) 1L else 0L
                        codes <- as.integer(var_i)
                        rows <- codes + adj
                        if (ncols_so_far == 0L) {
                            ## firstfactor — the contrast rows indexed by
                            ## the factor codes exactly as the C walk.
                            for (cj in seq_len(ncol(cm))) {
                                col <- rep(NA_real_, n)
                                valid <- !is.na(codes)
                                col[valid] <- cm[rows[valid] + (cj - 1L) * nrow(cm)]
                                X[, term_start + cj - 1L] <- col
                            }
                            ncols_so_far <- ncol(cm)
                        } else {
                            ## addfactor — existing columns multiply by
                            ## each contrast column, old fastest.
                            old <- ncols_so_far
                            newc <- ncol(cm)
                            base_cols <- X[, seq.int(term_start, length.out = old), drop = FALSE]
                            for (ck in seq_len(newc)) {
                                contrast_col <- rep(NA_real_, n)
                                valid <- !is.na(codes)
                                contrast_col[valid] <- cm[rows[valid] + (ck - 1L) * nrow(cm)]
                                for (cj in seq_len(old)) {
                                    X[, term_start + (ck - 1L) * old + cj - 1L] <-
                                        base_cols[, cj] * contrast_col
                                }
                            }
                            ncols_so_far <- old * newc
                        }
                    } else {
                        vals <- matrix(as.numeric(var_i), nrow = n, ncol = columns[i])
                        if (ncols_so_far == 0L) {
                            ## firstvar — the numeric columns land verbatim.
                            for (cj in seq_len(columns[i]))
                                X[, term_start + cj - 1L] <- vals[, cj]
                            ncols_so_far <- columns[i]
                        } else {
                            ## addvar — existing columns multiply by each
                            ## numeric column, old fastest.
                            old <- ncols_so_far
                            newc <- columns[i]
                            base_cols <- X[, seq.int(term_start, length.out = old), drop = FALSE]
                            for (ck in seq_len(newc)) {
                                for (cj in seq_len(old)) {
                                    X[, term_start + (ck - 1L) * old + cj - 1L] <-
                                        base_cols[, cj] * vals[, ck]
                                }
                            }
                            ncols_so_far <- old * newc
                        }
                    }
                }
            }
            colpos <- colpos + count[j]
        }
    }
    dimnames(X) <- list(rnames, xnames)
    attr(X, "assign") <- assign_vec
    X
}

# GNU's model.matrix.default exactly — the frame arrangement, character
# conversion, contrast assignment, and contrasts.arg lattice exactly as
# stats arranges, delegating design construction to the registered routine.
model.matrix.default <- function(object, data = environment(object),
                                 contrasts.arg = NULL, xlev = NULL, ...) {
    t <- if (missing(data)) terms(object) else terms(object, data = data)
    if (is.null(attr(data, "terms")))
        data <- model.frame(object, data, xlev = xlev)
    else {
        if (is.null(contrasts.arg)) {
            design <- .Internal(rportAdditiveDesign(t, data, TRUE, getOption("contrasts")))
            if (!is.null(design)) return(design)
        }
        reorder <- match(vapply(as.list(attr(t, "variables")), deparse2, "")[-1L],
                         names(data))
        if (anyNA(reorder))
            stop("model frame and formula mismatch in model.matrix()")
        if (!identical(reorder, seq_len(ncol(data))))
            data <- data[, reorder, drop = FALSE]
    }
    int <- attr(t, "response")
    if (length(data)) {
        contr.funs <- as.character(getOption("contrasts"))
        namD <- names(data)
        ## turn any character columns into factors
        for (i in namD)
            if (is.character(data[[i]]))
                data[[i]] <- factor(data[[i]])
        isF <- vapply(data, function(x) is.factor(x) || is.logical(x), NA)
        isF[int] <- FALSE
        isOF <- vapply(data, is.ordered, NA)
        for (nn in namD[isF])            # drop response
            if (is.null(attr(data[[nn]], "contrasts")))
                contrasts(data[[nn]]) <- contr.funs[1L + isOF[nn]]
        if (!is.null(contrasts.arg)) {
            if (!is.list(contrasts.arg))
                warning("non-list contrasts argument ignored")
            else {
                if (is.null(namC <- names(contrasts.arg)))
                    stop("'contrasts.arg' argument must be named")
                for (nn in namC) {
                    if (is.na(ni <- match(nn, namD)))
                        warning(gettextf("variable '%s' is absent, its contrast will be ignored", nn),
                                domain = NA)
                    else {
                        ca <- contrasts.arg[[nn]]
                        if (is.matrix(ca)) contrasts(data[[ni]], ncol(ca)) <- ca
                        else contrasts(data[[ni]]) <- ca
                    }
                }
            }
        }
    } else {
        isF <- FALSE
        data[["x"]] <- raw(nrow(data))
    }
    ans <- .External2(C_modelmatrix, t, data)
    if (any(isF))
        attr(ans, "contrasts") <- lapply(data[isF], attr, "contrasts")
    ans
}

# GNU's residuals/fitted extractors exactly.
residuals <- function(object, ...) UseMethod("residuals")
