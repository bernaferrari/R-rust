# GNU's aggregate.ts exactly — the frequency-grouped aggregation exactly
# as the arrangement arranges.
aggregate.ts <- function(x, nfrequency = 1, FUN = sum, ndeltat = 1,
                         ts.eps = getOption("ts.eps"), ...) {
    x <- as.ts(x)
    ofrequency <- tsp(x)[3L]
    FUN <- match.fun(FUN)
    if (missing(nfrequency))
        nfrequency <- 1 / ndeltat
    if ((nfrequency > 1) && (abs(nfrequency - round(nfrequency)) < ts.eps))
        nfrequency <- round(nfrequency)
    if (nfrequency == ofrequency)
        return(x)
    ratio <- ofrequency / nfrequency
    if (abs(ratio - round(ratio)) > ts.eps)
        stop(gettextf("cannot change frequency from %g to %g",
                      ofrequency, nfrequency), domain = NA)
    len <- trunc((ofrequency / nfrequency) + ts.eps)
    mat <- is.matrix(x)
    if (mat)
        cn <- colnames(x)
    nstart <- tsp(x)[1L]
    x <- as.matrix(x)
    nend <- floor(nrow(x) / len) * len
    x <- apply(array(c(x[1:nend, ]), dim = c(len, nend / len, ncol(x))),
               MARGIN = c(2L, 3L), FUN = FUN, ...)
    if (!mat)
        x <- as.vector(x)
    else colnames(x) <- cn
    ts(x, start = nstart, frequency = nfrequency)
}



aggregate.formula <- function(x, data, FUN, ..., subset, na.action = na.omit) {
    if (missing(x)) stop("argument 'x' is  missing -- it has been renamed from 'formula'")
    if (!inherits(x, "formula")) stop("argument 'x' must be a formula")
    if (length(x) != 3L) stop("formula 'x' must have both left and right hand sides")
    # Preserve which arguments were supplied so model.frame can select the
    # data or session policy when na.action was omitted.
    mf <- match.call(expand.dots = FALSE)
    mf$... <- mf$FUN <- NULL
    names(mf)[match("x", names(mf))] <- "formula"
    mf[[1L]] <- quote(stats::model.frame)
    mf <- eval(mf, parent.frame())
    lhs <- if (is.matrix(mf[[1L]])) as.data.frame(mf[[1L]]) else mf[1L]
    aggregate.data.frame(lhs, mf[-1L], FUN = FUN, ...)
}

aggregate <- function(x, ...) UseMethod("aggregate")


# GNU's aggregate.default exactly as stats/R/aggregate.R arranges — time
# series route through their own method, everything else frames first.
aggregate.default <- function(x, ...)
{
    if(is.ts(x))
        aggregate.ts(as.ts(x), ...)
    else
        aggregate.data.frame(as.data.frame(x), ...)
}


# GNU's aggregate.data.frame exactly as stats/R/aggregate.R arranges —
# the zero-padded factor interaction key ordering the groups, split-FUN
# application per column, the simplification lattice preserving genuine
# classes, and the grouped rows sorted into key order exactly as the
# match(sort(unique(grp)), grp) arrangement arranges.
aggregate.data.frame <- function(x, by, FUN, ..., simplify = TRUE, drop = TRUE)
{
    if(!is.data.frame(x)) x <- as.data.frame(x)
    ## Do this here to avoid masking by non-function (could happen)
    FUN <- match.fun(FUN)

    if(NROW(x) == 0L) stop("no rows to aggregate")
    if(NCOL(x) == 0L) {
        ## fake it
        x <- data.frame(x = rep(1, NROW(x)))
        return(aggregate.data.frame(x, by, function(x) 0L)[seq_along(by)])
    }
    if(!is.list(by))
        stop("'by' must be a list")
    if(is.null(names(by)) && length(by))
        names(by) <- paste0("Group.", seq_along(by))
    else {
        nam <- names(by)
        ind <- which(!nzchar(nam))
        names(by)[ind] <- paste0("Group.", ind)
    }

    if(any(lengths(by) != NROW(x)))
        stop("arguments must have same length")

    y <- as.data.frame(by, stringsAsFactors = FALSE)
    ## Plain, complete numeric columns need no row filtering. Classed
    ## columns must still get their subsetting methods even for all TRUE.
    keep <- complete.cases(by)
    complete <- all(keep) && .Internal(rportNumericFrame(y)) && .Internal(rportNumericFrame(x))
    if (!complete) {
        y <- y[keep, , drop = FALSE]
        x <- x[keep, , drop = FALSE]
    }
    nrx <- NROW(x)

    ## Generate a group identifier vector with integers and dots.
    ident <- function(x) {
        y <- as.factor(x)
        l <- length(levels(y))
        s <- as.character(seq_len(l))
        n <- nchar(s)
        levels(y) <- paste0(strrep("0", n[l] - n), s)
        y # levels used for drop = FALSE
    }
    ## A single complete numeric key already has the desired sort order.
    ## Use integer codes for grouping without formatting padded labels.
    single <- missing(drop) && ncol(y) == 1L && (complete ||
        (.Internal(rportNumericFrame(y)) && .Internal(rportNumericFrame(x))))
    if (single) {
        ## Complete numeric values produce dense factor codes in key order.
        ## Reuse the same factor for every column instead of refactoring it.
        key <- as.factor(y[[1L]])
        grp <- as.integer(key)
    } else grp <- lapply(y, ident)
    multi.y <- !drop && ncol(y)
    if(multi.y) {
        lev <- lapply(grp, levels)
	y <- as.list(y)
        for (i in seq_along(y)) {
            z <- y[[i]][match(lev[[i]], grp[[i]])]
            if(is.factor(z) && any(keep <- is.na(z)))
                z[keep] <- levels(z)[keep]
            y[[i]] <- z
        }
        eGrid <- function(L)
            expand.grid(L, KEEP.OUT.ATTRS = FALSE, stringsAsFactors = FALSE)
	y <- eGrid(y)
    }
    if (!single) grp <- if(ncol(y)) {
        names(grp) <- NULL
	do.call(paste, c(rev(grp), list(sep = ".")))
    } else
	integer(nrx)
    if(multi.y) {
        lev <- as.list(eGrid(lev))
        names(lev) <- NULL
        lev <- do.call(paste, c(rev(lev), list(sep = ".")))
    } else {
        keys <- if (single) seq_along(levels(key)) else sort(unique(grp))
        y <- y[match(keys, grp, 0L), , drop = FALSE]
    }
    z <- lapply(x,
                function(e) {
                    ## In case of a common length > 1, sapply() gives
                    ## the transpose of what we need ...
		    ans <- lapply(X = unname(split(e, if (single) key else grp)), FUN = FUN, ...)
                    if(simplify &&
                       length(len <- unique(lengths(ans))) == 1L) {
                        if(len == 1L) {
                            cl <- lapply(ans, oldClass)
                            cl1 <- cl[[1L]]
			    ans <- if(!is.null(cl1) &&
                                      all(vapply(cl, identical, NA,
                                                 y = cl1)))
                                       do.call(c, ans)
                                   else
                                       unlist(ans, recursive = FALSE,
                                              use.names = FALSE)
                        } else if(len > 1L)
			    ans <- matrix(unlist(ans, recursive = FALSE, use.names = FALSE),
                                          ncol = len,
                                          byrow = TRUE,
					  dimnames =
					      if(!is.null(nms <- names(ans[[1L]])))
						  list(NULL, nms) ## else NULL
					  )
                    }
                    ans
                })
    len <- length(y)
    if(multi.y) {
	keep <- match(lev, sort(unique(grp)))
	for(i in seq_along(z))
	    y[[len + i]] <- if(is.matrix(z[[i]]))
				 z[[i]][keep, , drop = FALSE]
			    else z[[i]][keep]
    } else
	for(i in seq_along(z))
	    y[[len + i]] <- z[[i]]
    names(y) <- c(names(by), names(x))
    row.names(y) <- NULL
    y
}
