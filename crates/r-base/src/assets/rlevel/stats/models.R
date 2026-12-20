## GNU's terms.formula exactly — an R-level port of C_termsform in
## src/library/stats/src/model.c.  The lattice mirrors the C arrangement
## step for step: variables install in first-scan order, terms encode as
## bit sets over those variables, the formula algebra (+ - * : ^ / %in%
## and the 0/1 intercept markers) expands exactly as EncodeVars arranges,
## terms sort by bit count stable in first-appearance order, and every
## factor column entry codes 1 (contrasts) or 2 (dummy indicators)
## exactly as the Statistical-Models-in-S heuristic in TermCode arranges.
terms.formula <- function(x, specials = NULL, abb = NULL, data = NULL,
                          neg.out = TRUE, keep.order = FALSE,
                          simplify = FALSE, ..., allowDotAsName = FALSE) {
    if (!missing(abb))
        .Deprecated(msg = gettextf("setting '%s' in terms.formula() is deprecated", "abb"))
    if (!missing(neg.out))
        .Deprecated(msg = gettextf("setting '%s' in terms.formula() is deprecated", "neg.out"))
    if (simplify) {
        fixFormulaObject <- function(object) {
            Terms <- terms(object)
            tmp <- attr(Terms, "term.labels")
            ind <- grep("|", tmp, fixed = TRUE)
            if (length(ind)) tmp[ind] <- paste("(", tmp[ind], ")")
            if (length(ind <- attr(Terms, "offset"))) {
                tmp2 <- as.character(attr(Terms, "variables"))[-1L]
                tmp <- c(tmp, tmp2[ind])
            }
            rhs <- if (length(tmp)) paste(tmp, collapse = " + ") else "1"
            if (!attr(Terms, "intercept")) rhs <- paste(rhs, "- 1")
            if (length(form <- formula(object)) > 2L) {
                res <- formula(paste("lhs ~", rhs))
                res[[2L]] <- form[[2L]]
                res
            } else formula(paste("~", rhs))
        }
    }
    if (!is.null(data) && !is.environment(data) && !is.data.frame(data))
        data <- as.data.frame(data, optional = TRUE)

    ## The additive parser checks the two-sided tilde call and attaches
    ## the complete terms attributes to a fresh copy in one pass.
    if (!simplify && missing(keep.order) && missing(specials) &&
        identical(class(x), "formula")) {
        ans <- .Internal(rportAdditiveTerms(x))
        if (!is.null(ans)) return(ans)
    }
    if (!is.call(x) || !identical(x[[1L]], as.name("~")) ||
        (length(x) != 2L && length(x) != 3L))
        stop("argument is not a valid model")
    sym_tilde <- as.name("~")
    sym_plus <- as.name("+")
    sym_minus <- as.name("-")
    sym_colon <- as.name(":")
    sym_star <- as.name("*")
    sym_in <- as.name("%in%")
    sym_slash <- as.name("/")
    sym_caret <- as.name("^")
    sym_paren <- as.name("(")
    sym_dot <- as.name(".")

    deparse1line <- function(expr) {
        if (is.symbol(expr)) {
            nm <- as.character(expr)
            if (nzchar(nm) && make.names(nm) == nm) return(nm)
            return(paste0("`", gsub("`", "\\\\`", nm, fixed = TRUE), "`"))
        }
        ## GNU deparse1line uses the maximum cutoff and retains line
        ## breaks inside expressions that still span multiple lines.
        deparse1(expr, collapse = "\n")
    }

    ## The framenames arrangement exactly as C_termsform: the data-frame
    ## names drive the dot substitution; a non-frame non-environment data
    ## argument is an error there.
    framenames <- NULL
    if (!is.null(data) && !is.environment(data)) {
        if (is.data.frame(data)) framenames <- names(data)
        else stop("'data' argument is of the wrong type")
    }
    haveDot <- FALSE
    ## The private extractors correspond to C helpers in GNU terms.formula.
    ## Their diagnostics belong to the public method invocation.
    termsCall <- sys.call()
    modelError <- function(message) stop(simpleError(message, call = termsCall))

    ## CheckRHS — a dot expansion must not re-include the response when the
    ## response name is itself a frame column exactly as GNU arranges.
    if (!is.null(framenames) && length(x) == 3L) {
        lhs <- x[[2L]]
        check <- function(v) {
            if (is.call(v)) {
                for (i in seq_along(v)) v[[i]] <- check(v[[i]])
                return(v)
            }
            if (is.symbol(v) && length(framenames)) {
                hit <- match(as.character(v), framenames)
                if (!is.na(hit)) framenames <<- framenames[-hit]
            }
            v
        }
        ## MatchVar-like scan: GNU recurses the whole lhs expression tree.
        scan <- function(v) {
            if (is.pairlist(v) || is.call(v)) {
                for (i in seq_along(v)) scan(v[[i]])
            } else if (is.symbol(v)) {
                hit <- match(as.character(v), framenames)
                if (!is.na(hit)) framenames <<- framenames[-hit]
            }
            invisible(NULL)
        }
        scan(lhs)
    }

    ## The mutable termsform state exactly as the C globals arrange.
    intercept <- TRUE
    parity <- TRUE
    response <- FALSE
    varlist <- list()      # installed variable expressions in install order
    varsym <- character(0) # fast symbol name mirror (NA for non-symbols)
    nvar <- 0L

    isZeroOne <- function(v) is.numeric(v) && length(v) == 1L && (v == 0 || v == 1)
    isZero <- function(v) is.numeric(v) && length(v) == 1L && v == 0
    isOne <- function(v) is.numeric(v) && length(v) == 1L && v == 1

    ## MatchVar — structural equality of variable expressions exactly as
    ## the C arrangement: language objects recurse through CAR/CDR/TAG,
    ## numeric literals compare by value with NaN matching NA, symbols by
    ## identity, strings by content.
    matchVar <- function(var1, var2) {
        if (is.complex(var1) || is.complex(var2)) return(FALSE)
        if (is.null(var1) || is.null(var2)) return(is.null(var1) && is.null(var2))
        if ((is.pairlist(var1) || is.call(var1)) && (is.pairlist(var2) || is.call(var2))) {
            if (length(var1) != length(var2)) return(FALSE)
            if (!identical(names(var1), names(var2))) return(FALSE)
            for (i in seq_along(var1))
                if (!matchVar(var1[[i]], var2[[i]])) return(FALSE)
            return(TRUE)
        }
        if (identical(var1, var2)) return(TRUE)
        if ((is.numeric(var1) || is.logical(var1)) &&
            (is.numeric(var2) || is.logical(var2)) &&
            length(var1) == 1L && length(var2) == 1L) {
            if (is.na(var1) || is.na(var2)) return(is.na(var1) && is.na(var2))
            return(var1 == var2)
        }
        FALSE
    }

    enc_used <- logical(0)
    installVar <- function(var, in_encode = FALSE) {
        if (is.symbol(var)) {
            nm <- as.character(var)
            hit <- match(nm, varsym)
            if (!is.na(hit)) return(hit)
            idx <- length(varlist) + 1L
            varlist[[idx]] <<- var
            varsym[idx] <<- nm
            return(idx)
        }
        if (!is.call(var) && !(is.numeric(var) && length(var) == 1L &&
            (var == 0 || var == 1)))
            modelError("invalid term in model formula")
        for (i in seq_along(varlist))
            if (is.na(varsym[i]) && matchVar(var, varlist[[i]])) return(i)
        if (in_encode) {
            for (i in seq_along(varlist)) {
                if (is.na(varsym[i]) && !enc_used[i] && identical(var, varlist[[i]])) {
                    enc_used[i] <<- TRUE
                    return(i)
                }
            }
        }
        idx <- length(varlist) + 1L
        varlist[[idx]] <<- var
        varsym[idx] <<- NA_character_
        idx
    }

    ## ExtractVars — the recursive variable scan exactly as the C walk:
    ## the response installs first, then right-hand variables in scan
    ## order; a dot installs the frame columns in frame order.
    ## Left-deep `+`/`-` chains are peeled iteratively to avoid exhausting
    ## the R call stack on long formulas (e.g. PR#16326).
    extractVars <- function(formula) {
        if (is.null(formula) || isZeroOne(formula)) return(invisible(NULL))
        if (is.symbol(formula)) {
            if (identical(formula, as.name("."))) {
                haveDot <<- TRUE
                if (!is.null(framenames)) {
                    for (nm in framenames) {
                        v <- as.name(nm)
                        if (is.na(match(nm, varsym))) installVar(v)
                    }
                } else installVar(formula)
            } else installVar(formula)
            return(invisible(NULL))
        }
        if (is.call(formula)) {
            op <- formula[[1L]]
            if (identical(op, as.name("~"))) {
                if (response) modelError("invalid model formula")
                if (length(formula) == 2L) {
                    response <<- FALSE
                    extractVars(formula[[2L]])
                } else {
                    response <<- TRUE
                    installVar(formula[[2L]])
                    extractVars(formula[[3L]])
                }
                return(invisible(NULL))
            }
            if ((identical(op, sym_plus) || identical(op, sym_minus)) &&
                length(formula) == 3L) {
                rhss <- list()
                cur <- formula
                repeat {
                    if (!is.call(cur) || length(cur) != 3L) break
                    cop <- cur[[1L]]
                    if (!identical(cop, sym_plus) && !identical(cop, sym_minus)) break
                    rhss[[length(rhss) + 1L]] <- cur[[3L]]
                    cur <- cur[[2L]]
                }
                extractVars(cur)
                for (k in rev(seq_along(rhss))) {
                    r <- rhss[[k]]
                    if (is.symbol(r) && !identical(r, sym_dot)) installVar(r)
                    else extractVars(r)
                }
                return(invisible(NULL))
            }
            if (identical(op, as.name("+"))) {
                len <- length(formula)
                if (len > 1L) extractVars(formula[[2L]])
                if (len > 2L) extractVars(formula[[3L]])
                return(invisible(NULL))
            }
            if (identical(op, as.name(":")) || identical(op, as.name("*")) ||
                identical(op, as.name("%in%")) || identical(op, as.name("/"))) {
                extractVars(formula[[2L]])
                extractVars(formula[[3L]])
                return(invisible(NULL))
            }
            if (identical(op, as.name("^"))) {
                if (!is.numeric(formula[[3L]])) modelError("invalid power in formula")
                extractVars(formula[[2L]])
                return(invisible(NULL))
            }
            if (identical(op, as.name("-"))) {
                len <- length(formula)
                if (len == 2L) extractVars(formula[[2L]])
                else {
                    extractVars(formula[[2L]])
                    extractVars(formula[[3L]])
                }
                return(invisible(NULL))
            }
            if (identical(op, as.name("("))) {
                extractVars(formula[[2L]])
                return(invisible(NULL))
            }
            installVar(formula)
            return(invisible(NULL))
        }
        modelError("invalid model formula in ExtractVars")
    }

    extractVars(x)
    nvar <- length(varlist)

    ## The bit-set lattice exactly as the C arrangement — terms are logical
    ## vectors of length nvar with bit i marking variable i.
    allocTerm <- function() logical(nvar)
    setBit <- function(term, which, value) { term[which] <- value; term }
    orBits <- function(t1, t2) t1 | t2
    termZero <- function(term) !any(term)
    termEqual <- function(t1, t2) identical(t1, t2)
    bitCount <- function(term) sum(term)

    ## TrimRepeats — duplicate and zero-term removal exactly as the C
    ## arrangement: leading zero terms drop first, then duplicates and
    ## interior zero terms, first occurrences surviving in place.
    trimRepeats <- function(list) {
        if (!length(list)) return(list)
        while (length(list) && termZero(list[[1L]])) list <- list[-1L]
        if (length(list) <= 1L) return(list)
        keep <- rep(TRUE, length(list))
        for (i in 2:length(list)) {
            if (termZero(list[[i]])) { keep[i] <- FALSE; next }
            for (j in seq_len(i - 1L)) {
                if (keep[j] && termEqual(list[[i]], list[[j]])) {
                    keep[i] <- FALSE
                    break
                }
            }
        }
        list[keep]
    }

    stripTerm <- function(term, list) {
        if (termZero(term)) intercept <<- FALSE
        if (!length(list)) return(list)
        keep <- rep(TRUE, length(list))
        for (i in seq_along(list))
            if (termEqual(term, list[[i]])) keep[i] <- FALSE
        list[keep]
    }

    encodeVars <- function(formula) {
        if (is.null(formula)) return(list())
        if (isOne(formula)) {
            intercept <<- parity
            return(list())
        }
        if (isZero(formula)) {
            intercept <<- !parity
            return(list())
        }
        if (is.symbol(formula)) {
            if (identical(formula, as.name(".")) && !is.null(framenames)) {
                out <- list()
                if (!length(framenames)) return(out)
                duplicate <- anyDuplicated(framenames)
                if (duplicate)
                    modelError(gettextf("duplicated name '%s' in data frame using '.'",
                                        framenames[[duplicate]]))
                for (nm in framenames) {
                    which <- installVar(as.name(nm))
                    term <- allocTerm()
                    term[which] <- TRUE
                    out[[length(out) + 1L]] <- term
                }
                return(out)
            }
            which <- installVar(formula)
            term <- allocTerm()
            term[which] <- TRUE
            return(list(term))
        }
        if (is.call(formula)) {
            op <- formula[[1L]]
            if (identical(op, as.name("~"))) {
                if (length(formula) == 2L) return(encodeVars(formula[[2L]]))
                return(encodeVars(formula[[3L]]))
            }
            if ((identical(op, sym_plus) || identical(op, sym_minus)) &&
                length(formula) == 3L) {
                ops <- character(0)
                rhss <- list()
                cur <- formula
                repeat {
                    if (!is.call(cur) || length(cur) != 3L) break
                    cop <- cur[[1L]]
                    if (identical(cop, sym_plus)) {
                        ops[length(ops) + 1L] <- "+"
                    } else if (identical(cop, sym_minus)) {
                        ops[length(ops) + 1L] <- "-"
                    } else {
                        break
                    }
                    rhss[[length(rhss) + 1L]] <- cur[[3L]]
                    cur <- cur[[2L]]
                }
                left <- encodeVars(cur)
                for (k in rev(seq_along(rhss))) {
                    r <- rhss[[k]]
                    if (ops[k] == "+") {
                        right <- encodeVars(r)
                        left <- trimRepeats(c(left, right))
                    } else if (is.symbol(r) && !identical(r, sym_dot)) {
                        if (length(left)) {
                            w_idx <- match(as.character(r), varsym)
                            if (!is.na(w_idx)) {
                                keep <- rep(TRUE, length(left))
                                for (i in seq_along(left)) {
                                    li <- left[[i]]
                                    if (li[w_idx] && sum(li) == 1L) keep[i] <- FALSE
                                }
                                left <- left[keep]
                            }
                        }
                    } else {
                        parity <<- !parity
                        right <- encodeVars(r)
                        parity <<- !parity
                        for (t in right) left <- stripTerm(t, left)
                    }
                }
                return(left)
            }
            if (identical(op, as.name("+"))) {
                len <- length(formula)
                if (len == 2L) return(encodeVars(formula[[2L]]))
                left <- encodeVars(formula[[2L]])
                right <- encodeVars(formula[[3L]])
                return(trimRepeats(c(left, right)))
            }
            if (identical(op, as.name(":"))) {
                left <- encodeVars(formula[[2L]])
                right <- encodeVars(formula[[3L]])
                cross <- list()
                for (l in left) for (r in right)
                    cross[[length(cross) + 1L]] <- orBits(l, r)
                return(trimRepeats(cross))
            }
            if (identical(op, as.name("*"))) {
                left <- encodeVars(formula[[2L]])
                right <- encodeVars(formula[[3L]])
                cross <- list()
                for (l in left) for (r in right)
                    cross[[length(cross) + 1L]] <- orBits(l, r)
                return(trimRepeats(c(left, right, cross)))
            }
            if (identical(op, as.name("%in%"))) {
                left <- encodeVars(formula[[2L]])
                right <- encodeVars(formula[[3L]])
                combined <- allocTerm()
                for (t in right) combined <- combined | t
                for (i in seq_along(left)) left[[i]] <- combined | left[[i]]
                return(trimRepeats(left))
            }
            if (identical(op, as.name("/"))) {
                left <- encodeVars(formula[[2L]])
                right <- encodeVars(formula[[3L]])
                combined <- allocTerm()
                for (t in left) combined <- combined | t
                for (i in seq_along(right)) right[[i]] <- combined | right[[i]]
                return(trimRepeats(c(left, right)))
            }
            if (identical(op, as.name("^"))) {
                ip <- as.integer(formula[[3L]])
                if (is.na(ip) || ip <= 1L) modelError("invalid power in formula")
                left <- encodeVars(formula[[2L]])
                right <- left
                term <- list()
                for (i in seq_len(ip - 1L)) {
                    cross <- list()
                    for (l in left) for (r in right)
                        cross[[length(cross) + 1L]] <- orBits(l, r)
                    term <- trimRepeats(cross)
                    right <- term
                }
                return(term)
            }
            if (identical(op, as.name("-"))) {
                len <- length(formula)
                if (len == 2L) {
                    left <- list()
                    parity <<- !parity
                    right <- encodeVars(formula[[2L]])
                    parity <<- !parity
                } else {
                    left <- encodeVars(formula[[2L]])
                    parity <<- !parity
                    right <- encodeVars(formula[[3L]])
                    parity <<- !parity
                }
                for (t in right) left <- stripTerm(t, left)
                return(left)
            }
            if (identical(op, as.name("("))) {
                return(encodeVars(formula[[2L]]))
            }
            which <- installVar(formula, in_encode = TRUE)
            term <- allocTerm()
            term[which] <- TRUE
            return(list(term))
        }
        modelError("invalid model formula in EncodeVars")
    }

    enc_used <- logical(nvar)
    formula_terms <- encodeVars(x)

    ## Step 2a — variable names exactly as deparse1line arranges.
    varnames <- vapply(varlist, deparse1line, "")

    ## Step 2b — offsets: variables whose names carry the offset( prefix
    ## leave the term lattice entirely and record their variable indices
    ## exactly as the C arrangement arranges.
    is_offset <- startsWith(varnames, "offset(")
    if (length(x) == 3L && length(is_offset)) is_offset[1L] <- FALSE
    offset_idx <- which(is_offset)
    if (length(offset_idx)) {
        if (length(formula_terms)) {
            drop_term <- vapply(formula_terms, function(t) any(t[offset_idx]), TRUE)
            formula_terms <- formula_terms[!drop_term]
        }
    }

    ## Step 3 — stable reorder by bit count exactly as the C arrangement;
    ## keep.order leaves the lattice in first-appearance order.
    counts <- if (length(formula_terms)) vapply(formula_terms, bitCount, 0L) else integer(0)
    if (length(formula_terms) && !keep.order) {
        ord <- order(counts)
        formula_terms <- formula_terms[ord]
        counts <- counts[ord]
    }

    ## Step 4 — the factors pattern exactly as TermCode arranges: entries
    ## code 1 for contrasts and 2 for dummy indicators, the heuristic
    ## scanning preceding terms (in final sorted order) for a superset of
    ## the marginal term with the variable eliminated.
    termCode <- function(termlist, which_term, which_bit) {
        margin <- termlist[[which_term]]
        margin[which_bit] <- FALSE
        if (!any(margin)) return(1L)
        if (which_term > 1L) {
            for (j in seq_len(which_term - 1L)) {
                ct <- termlist[[j]]
                if (!any(margin & !ct)) return(1L)
            }
        }
        2L
    }
    nterm <- length(formula_terms)
    if (nterm > 0L) {
        facs <- matrix(0L, nrow = nvar, ncol = nterm)
        for (j in seq_len(nterm)) {
            for (i in which(formula_terms[[j]])) {
                facs[i, j] <- termCode(formula_terms, j, i)
            }
        }
    } else {
        ## GNU's empty lattice exactly — the zero-term factors attribute is
        ## a bare zero-length integer vector, no dim, exactly as the
        ## allocVector(INTSXP, 0) arrangement arranges.
        facs <- integer(0)
    }

    ## Step 5 — term labels joining the variable names in bit order exactly
    ## as the C arrangement arranges.
    labels <- character(nterm)
    if (nterm > 0L) {
        for (j in seq_len(nterm)) {
            bits <- which(formula_terms[[j]])
            labels[j] <- paste(varnames[bits], collapse = ":")
        }
        dimnames(facs) <- list(varnames, labels)
    }

    ## specials — variable indices of calls headed by each special exactly
    ## as the C arrangement arranges.
    specials_attr <- NULL
    if (!is.null(specials)) {
        specials_attr <- vector("list", length(specials))
        names(specials_attr) <- specials
        for (j in seq_along(specials)) {
            ss <- specials[j]
            hits <- integer(0)
            for (l in seq_along(varlist)) {
                call <- varlist[[l]]
                if (is.call(call) && is.symbol(call[[1L]]) &&
                    identical(as.character(call[[1L]]), ss))
                    hits <- c(hits, as.integer(l))
            }
            if (length(hits)) specials_attr[[j]] <- hits
        }
        specials_attr <- as.pairlist(specials_attr)
    }

    ## Step 6 — the dot substitution rewriting the retained formula
    ## syntactically exactly as ExpandDots arranges.
    ans <- x
    if (haveDot) {
        if (length(framenames)) {
            rhs <- as.name(framenames[[1L]])
            if (length(framenames) > 1L) {
                for (i in 2:length(framenames))
                    rhs <- as.call(list(as.name("+"), rhs, as.name(framenames[[i]])))
            }
            expandDots <- function(node, dotexp, wrap = FALSE) {
                if (is.symbol(node) && identical(node, as.name("."))) {
                    if (wrap) return(as.call(list(sym_paren, dotexp)))
                    return(dotexp)
                }
                if (is.call(node)) {
                    op <- node[[1L]]
                    is_plus <- is.symbol(op) && identical(op, as.name("+"))
                    is_paren <- is.symbol(op) && identical(op, sym_paren)
                    is_tilde <- is.symbol(op) && identical(op, as.name("~"))
                    for (i in seq_along(node)) {
                        if (i == 1L) next
                        child_wrap <- if (is_tilde || is_paren) {
                            FALSE
                        } else if (is_plus && i == 2L) {
                            FALSE
                        } else {
                            length(framenames) > 1L
                        }
                        node[[i]] <- expandDots(node[[i]], dotexp, child_wrap)
                    }
                    return(node)
                }
                if (is.pairlist(node)) {
                    for (i in seq_along(node)) node[[i]] <- expandDots(node[[i]], dotexp, wrap)
                    return(node)
                }
                node
            }
            if (length(ans) == 3L) ans[[3L]] <- expandDots(ans[[3L]], rhs, FALSE)
            else ans[[2L]] <- expandDots(ans[[2L]], rhs, FALSE)
        } else if (!allowDotAsName && is.null(names(data))) {
            stop("'.' in formula and no 'data' argument")
        }
    }

    ## The attribute lattice exactly as the C arrangement orders it:
    ## variables, [offset], factors, term.labels, [specials], order,
    ## intercept, response, class.
    variables <- as.call(c(list(as.name("list")), varlist))
    attrs <- list(variables = variables)
    if (length(offset_idx)) attrs$offset <- as.integer(offset_idx)
    attrs$factors <- facs
    attrs$term.labels <- labels
    if (!is.null(specials_attr)) attrs$specials <- specials_attr
    attrs$order <- as.integer(counts)
    attrs$intercept <- as.integer(intercept)
    attrs$response <- as.integer(if (length(x) == 3L) 1L else 0L)
    attributes(ans) <- attrs
    attr(ans, "class") <- "terms"

    if (simplify) {
        a <- attributes(ans)
        ans <- fixFormulaObject(ans)
        attributes(ans) <- a
    }
    environment(ans) <- environment(x)
    if (!inherits(ans, "formula"))
        class(ans) <- c(oldClass(ans), "formula")
    ans
}
terms <- function(x, ...) UseMethod("terms")
