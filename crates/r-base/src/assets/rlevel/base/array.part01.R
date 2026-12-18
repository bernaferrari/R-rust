#  File src/library/base/R/array.R
#  Part of the R package, https://www.R-project.org
#
#  Copyright (C) 1995-2026 The R Core Team
#
#  This program is free software; you can redistribute it and/or modify
#  it under the terms of the GNU General Public License as published by
#  the Free Software Foundation; either version 2 of the License, or
#  (at your option) any later version.
#
#  This program is distributed in the hope that it will be useful,
#  but WITHOUT ANY WARRANTY; without even the implied warranty of
#  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
#  GNU General Public License for more details.
#
#  A copy of the GNU General Public License is available at
#  https://www.R-project.org/Licenses/

provideDimnames <-
function(x, sep = "", base = list(. = LETTERS), unique = TRUE,
         use.names = FALSE)
{
    ## provide dimnames and optionally names(dimnames) where missing,
    ## not copying 'x' unnecessarily
    dx <- dim(x)
    dnx <- dimnames(x)
    if(new <- is.null(dnx))
	dnx <- vector("list", length(dx))
    k <- length(M <- lengths(base))
    for(i in which(vapply(dnx, is.null, NA))) {
	ii <- 1L+(i-1L) %% k # recycling
        ss <- seq_len(dx[i]) - 1L # dim could be zero
	bi <- base[[ii]][1L+ (ss %% M[ii])]
	dnx[[i]] <- if(unique) make.unique(bi, sep = sep) else bi
	new <- TRUE
    }
    if(use.names && !is.null(nbase <- names(base)) && # no names() or *some* non-"" names:
       (is.null(ndnx <- names(dnx)) || length(i <- which(!nzchar(ndnx))))) {
        nbi <- if(is.null(ndnx)) rep_len(nbase, length(dx))
               else nbase[1L + (i-1L) %% k]
        if(unique)
            nbi <- make.unique(nbi, sep = sep)
        names(dnx) <- if(is.null(ndnx)) nbi
                      else `[<-`(ndnx, i, nbi)
        new <- TRUE
    }
    if(new) dimnames(x) <- dnx
    x
}

## From src/library/base/R/matrix.R. Class methods own dimensions and length.
NROW <- function(x) if(length(d <- dim(x)))      d[1L] else length(x)
NCOL <- function(x)
    if(is.null(x)) 0L else if(length(d <- dim(x)) > 1L) d[2L] else 1L

slice.index <- function(x, MARGIN) {
    d <- dim(x)
    if (is.null(d))
        d <- length(x)
    n <- length(d)
    if (is.character(MARGIN)) {
        dn <- dimnames(x)
        if (is.null(dnn <- names(dn)))
            stop("'x' must have named dimnames")
        MARGIN <- match(MARGIN, dnn)
        if (anyNA(MARGIN))
            stop("not all elements of 'MARGIN' are names of dimensions")
    }
    if (!length(MARGIN) || any(MARGIN < 1L) || any(MARGIN > n))
        stop("incorrect value for 'MARGIN'")
    if (any(d == 0L))
        return(array(integer(), d))
    m <- MARGIN[1L]
    y <- rep.int(rep.int(1L:d[m], prod(d[seq_len(m - 1L)]) *
        rep.int(1L, d[m])), prod(d[seq.int(from = m + 1L, length.out = n - m)]))
    if (length(MARGIN) > 1L) {
        p <- d[m]
        for (m in MARGIN[-1L]) {
            y <- y + p * rep.int(rep.int(seq.int(0L, d[m] - 1L),
                prod(d[seq_len(m - 1L)]) * rep.int(1L, d[m])),
                prod(d[seq.int(from = m + 1L, length.out = n - m)]))
            p <- p * d[m]
        }
    }
    dim(y) <- d
    y
}

array2DF <- function(x, responseName = "Value", sep = "", base = list(LETTERS),
                     simplify = TRUE, allowLong = TRUE) {
    .df_helper <- function(x) {
        if (!is.list(x))
            return(integer(0))
        if (!all(vapply(x, inherits, TRUE, "data.frame")))
            return(integer(0))
        if (length(unique(vapply(x, ncol, 1L))) > 1L)
            return(integer(0))
        if (length(unique(lapply(x, colnames))) > 1L)
            return(integer(0))
        return(vapply(x, nrow, 1L))
    }
    .unvec_helper <- function(x) {
        if (!is.list(x))
            return(integer(0))
        if (!all(vapply(x, is.atomic, TRUE)))
            return(integer(0))
        if (!all(vapply(x, function(v) is.null(names(v)), TRUE)))
            return(integer(0))
        return(vapply(x, length, 1L))
    }
    keys <- do.call(expand.grid, c(dimnames(provideDimnames(x,
        sep = sep, base = base)), KEEP.OUT.ATTRS = FALSE, stringsAsFactors = FALSE))
    vals <- NULL
    if (simplify) {
        dfrows <- .df_helper(x)
        if (length(dfrows))
            return(cbind(keys[rep(seq_along(dfrows), dfrows), , drop = FALSE],
                         do.call(rbind, x)))
        if (allowLong) {
            unvecrows <- .unvec_helper(x)
            if (length(unvecrows))
                return(cbind(keys[rep(seq_along(unvecrows), unvecrows), , drop = FALSE],
                             structure(data.frame(V = do.call(c, x)), names = responseName)))
        }
        x <- simplify2array(c(x))
        if (is.array(x)) {
            vals <- asplit(x, 1L)
            if (is.null(names(vals)))
                names(vals) <- paste0(responseName, sep, seq_along(vals))
        }
    }
    if (is.null(vals)) {
        vals <- list(c(x))
        names(vals) <- responseName
    }
    cbind(keys, list2DF(vals))
}
