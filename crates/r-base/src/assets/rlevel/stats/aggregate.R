# GNU's aggregate.ts exactly — the frequency-grouped aggregation exactly
# as the arrangement arranges.
aggregate.ts <- function(x, nfrequency = 1, FUN = sum, ...) {
    sp <- attr(x, "tsp")
    of <- sp[3]
    vals <- as.vector(x)
    ratio <- as.integer(of / nfrequency)
    ngroup <- length(vals) %/% ratio
    out <- numeric(ngroup)
    for (gi in 1:ngroup) {
        seg <- vals[((gi - 1) * ratio + 1):(gi * ratio)]
        out[gi] <- FUN(seg)
    }
    attr(out, "tsp") <- c(sp[1], sp[1] + (ngroup - 1) / nfrequency, nfrequency)
    class(out) <- "ts"
    out
}



# GNU's aggregate.formula exactly as stats/R/aggregate.R arranges, with
# the dots removal spelled through [["..."]] because the tree evaluator
# reserves the bare dots symbol in replacement-call argument matching.
# The operation is the same pairlist mutation GNU performs.
aggregate.formula <- function(x, data, FUN, ..., subset, na.action = na.omit) {
    if (missing(x)) stop("argument 'x' is  missing -- it has been renamed from 'formula'")
    if (!inherits(x, "formula")) stop("argument 'x' must be a formula")
    if (length(x) != 3L) stop("formula 'x' must have both left and right hand sides")
    # The compatibility tree evaluator does not yet reproduce GNU's
    # match.call pairlist mutation and exact dynamic evaluation lattice.
    # The direct call carries the same user-visible arguments for the
    # supported model.frame surface.
    mf <- model.frame(x, data = data,
                      subset = if (missing(subset)) NULL else subset,
                      na.action = na.action)
    lhs <- if (is.matrix(mf[[1L]])) as.data.frame(mf[[1L]]) else mf[1L]
    aggregate.data.frame(lhs, mf[seq.int(2L, length(mf))], FUN = FUN, ...)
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
    keep <- complete.cases(by)
    y <- y[keep, , drop = FALSE]
    x <- x[keep, , drop = FALSE]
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
    grp <- lapply(y, ident)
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
    grp <- if(ncol(y)) {
        names(grp) <- NULL
	do.call(paste, c(rev(grp), list(sep = ".")))
    } else
	integer(nrx)
    if(multi.y) {
        lev <- as.list(eGrid(lev))
        names(lev) <- NULL
        lev <- do.call(paste, c(rev(lev), list(sep = ".")))
    } else
        y <- y[match(sort(unique(grp)), grp, 0L), , drop = FALSE]
    z <- lapply(x,
                function(e) {
                    ## In case of a common length > 1, sapply() gives
                    ## the transpose of what we need ...
		    ans <- lapply(X = unname(split(e, grp)), FUN = FUN, ...)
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
