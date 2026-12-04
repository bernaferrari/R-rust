#  File src/library/base/R/format.R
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

## Here in base, as used by summary.table()'s printing
## NB:  stats ::: format_perc()
format.pval <- function(pv, digits = max(1L, getOption("digits") - 2L),
			eps = .Machine$double.eps, na.form = "NA", ...)
{
    ## Format  P values; auxiliary for print.summary.[g]lm(.)

    if((has.na <- any(ina <- is.na(pv)))) pv <- pv[!ina]
    ## Better than '0.0' for very small values `is0':
    r <- character(length(is0 <- pv < eps))
    if(any(!is0)) {
	rr <- pv <- pv[!is0]
	## be smart -- differ for fixp. and expon. display:
	expo <- floor(log10(ifelse(pv > 0, pv, 1e-50)))
	fixp <- expo >= -3 | (expo == -4 & digits>1)
	if(any( fixp)) rr[ fixp] <- format(pv[ fixp], digits = digits, ...)
	if(any(!fixp)) rr[!fixp] <- format(pv[!fixp], digits = digits, ...)
	r[!is0] <- rr
    }
    if(any(is0)) {
	digits <- max(1L, digits - 2L)
	if(any(!is0)) {
	    nc <- max(nchar(rr, type="w"))
	    if(digits > 1L && digits + 6L > nc)
		digits <- max(1L, nc - 7L)
	    sep <- if(digits == 1L && nc <= 6L) "" else " "
	} else sep <- if(digits == 1) "" else " "
	r[is0] <- paste("<", format(eps, digits = digits, ...), sep = sep)
    }
    if(has.na) { ## rarely
	rok <- r
	r <- character(length(ina))
	r[!ina] <- rok
	r[ina] <- na.form
    }
    r
}


format.data.frame <- function(x, ..., justify = "none", cut.names = TRUE)
{
    nc <- length(x)
    if(!nc) return(x) # 0 columns: evade problems, notably for nrow() > 0
    nr <- .row_names_info(x, 2L)
    rval <- vector("list", nc)
    for(i in seq_len(nc))
	rval[[i]] <- format(x[[i]], ..., justify = justify)
    lens <- vapply(rval, NROW, 1)
    if(any(lens != nr)) { # corrupt data frame, must have at least one column
	warning("corrupt data frame: columns will be truncated or padded with NAs")
	for(i in seq_len(nc)) {
	    len <- NROW(rval[[i]])
	    if(len == nr) next
            rval[[i]] <-
                if(length(dim(rval[[i]])) == 2L) {
                    if(len < nr)
                        rbind(rval[[i]], matrix(NA, nr-len, ncol(rval[[i]])))
                    else rval[[i]][seq_len(nr),]
                } else {
                    if(len < nr) c(rval[[i]], rep.int(NA, nr-len))
                    else rval[[i]][seq_len(nr)]
	    }
	}
    }
    for(i in seq_len(nc)) {
	if(is.character(rval[[i]]) && inherits(rval[[i]], "character"))
	    oldClass(rval[[i]]) <- "AsIs"
    }
    y <- as.data.frame.list(rval,
                            row.names = seq_len(nr),
                            col.names = names(x),
                            optional = TRUE, # <=> check.names = FALSE
                            fix.empty.names = FALSE, cut.names = cut.names)
    attr(y, "row.names") <- row.names(x)
    y
}

format <- function(x, ...) UseMethod("format")
format.default <- function(x, ...) .Internal(format(x,...))

## GNU's toString lattice exactly as base defines it — comma-collapse first,
## then width truncation with the four-dot overflow marker and the minimum
## six-column clipping width.
toString <- function(x, ...) UseMethod("toString")
toString.default <- function(x, width = NULL, ...)
{
    string <- paste(x, collapse = ", ")
    if (missing(width) || is.null(width) || width == 0)
        return(string)
    if (width < 0)
        stop("'width' must be positive")
    if (nchar(string, type = "w") > width) {
        width <- max(6, width)
        string <- paste0(strtrim(string, width - 4), "....")
    }
    string
}

## GNU's format.AsIs contract: character vectors and atomic matrices use the
## default formatting directly; other vectors format elementwise through
## toString(width = 12) after removing only the AsIs class, then right
## justify. The element loop follows GNU's vapply lattice. Atomic slices use
## `[` here because rport's apply-element boxing currently drops vector
## attributes; the visible one-element class lattice is GNU's exactly.
format.AsIs <- function(x, width = 12, ...)
{
    if (is.character(x) || (is.atomic(x) && is.matrix(x)))
        return(format.default(x, ...))
    if (is.null(width))
        width <- 12L
    rvec <- character(length(x))
    for (i in seq_along(x)) {
        y <- if (is.list(x)) x[[i]] else x[i]
        cl <- oldClass(y)
        if (m <- match("AsIs", cl, 0L)) {
            remaining <- cl[-m]
            if (length(remaining)) oldClass(y) <- remaining
            else attr(y, "class") <- NULL
        }
        rvec[i] <- toString(y, width = width, ...)
    }
    dim(rvec) <- dim(x)
    dimnames(rvec) <- dimnames(x)
    format.default(rvec, justify = "right")
}
