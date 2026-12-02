#  File src/library/stats/R/quantile.R
#  Part of the R package, https://www.R-project.org
#
#  Copyright (C) 1995-2025 The R Core Team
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

quantile <- function(x, ...) UseMethod("quantile")

quantile.POSIXt <- function(x, ...)
    .POSIXct(quantile(unclass(as.POSIXct(x)), ...), attr(x, "tzone"))

quantile.default <-
    function(x, probs = seq(0, 1, 0.25), na.rm = FALSE, names = TRUE,
             type = 7L, digits = 7,
             fuzz = if(type == 7L) 0 else 4 * .Machine$double.eps, ...)
{
    lx <- NULL
    if (is.factor(x)) {
        if (!is.ordered(x)) stop("(unordered) factors are not allowed")
        if (!any(type == c(1L, 3L))) stop("'type' must be 1 or 3 for ordered factors")
        lx <- levels(x)
        x <- as.integer(x)
    }
    qs <- .Internal(quantile(x, probs, na.rm, FALSE, type, fuzz))
    np <- length(probs)
    if(is.character(lx))
        qs <- factor(qs, levels = seq_along(lx), labels = lx, ordered = TRUE)
    if(names && np > 0L) {
	stopifnot(is.numeric(digits), digits >= 1)
	p <- probs
        p[which(p < 0)] <- 0
        p[which(p > 1)] <- 1
        names(qs) <- format_perc(p, digits=digits)
    }
    qs
}

##' Formatting() percentages the same way as quantile(*, names=TRUE).
##' Should be exported
##' NB format.pval() in 'base', needed by print.summary.table() ...
format_perc <- function(x, digits = max(2L, getOption("digits")),
			probability = TRUE, use.fC = length(x) < 100, ...)
{
    if(length(x)) {
	if(probability) x <- 100 * x
        text <- if (use.fC) formatC(x, format = "fg", width = 1, digits = digits)
                else format(x, trim = TRUE, digits = digits, ...)
        decimal <- grepl("[.]", text) & !grepl("[eE]", text)
        text[decimal] <- sub("[.]$", "", sub("0+$", "", text[decimal]))
        ans <- paste0(text, "%")
	ans[is.na(x)] <- "" # suppress NA% or NaN%
	ans
    } else character(0)
}

IQR <- function (x, na.rm = FALSE, type = 7)
    diff(quantile(as.numeric(x), c(0.25, 0.75), na.rm=na.rm, names = FALSE,
		  type = type))
