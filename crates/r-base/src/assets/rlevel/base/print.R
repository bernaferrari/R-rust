print <- function(x, ...) UseMethod("print")

print.default <- function(x, digits = NULL, quote = TRUE, na.print = NULL,
                          print.gap = NULL, right = FALSE, max = NULL,
			  width = NULL,
                          useSource = TRUE, ...)
{
    # Arguments are wrapped in another pairlist because we need to
    # forward them to recursive print() calls.
    args <- pairlist(
	digits = digits,
	quote = quote,
	na.print = na.print,
	print.gap = print.gap,
	right = right,
	max = max,
	width = width,
	useSource = useSource,
        ...
    )

    # Missing elements are not forwarded so we pass their
    # `missingness`. Also this helps decide whether to call show()
    # with S4 objects (if any argument print() is used instead).
    missings <- c(missing(digits), missing(quote), missing(na.print),
		  missing(print.gap), missing(right), missing(max),
		  missing(width),
		  missing(useSource))

    .Internal(print.default(x, args, missings))
}


print.function <- function (x, useSource = TRUE, ...)
    print.default(x, useSource = useSource, ...)

#  File src/library/base/R/by.R
#  Part of the R package, https://www.R-project.org
#
#  Copyright (C) 1995-2019 The R Core Team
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

by <- function(data, INDICES, FUN, ..., simplify = TRUE) UseMethod("by")

## prior to 2.7.0 this promoted vectors to data frames, but
## the data frame method dropped to a single column.
by.default <- function(data, INDICES, FUN, ..., simplify = TRUE)
{
    dd <- as.data.frame(data)
    if(length(dim(data)))
        by(dd, INDICES, FUN, ..., simplify = simplify)
    else {
        if(!is.list(INDICES)) {        # record the names for print.by
            IND <- list(INDICES)
            names(IND) <- deparse(substitute(INDICES))[1L] # FIXME? better: , nlines=1L  or deparse1()
        } else IND <- INDICES
        FUNx <- function(x) FUN(dd[x,], ...)
        nd <- nrow(dd)
	structure(eval(substitute(tapply(seq_len(nd), IND, FUNx,
                                         simplify = simplify)), dd),
		  call = match.call(),
		  class = "by")
    }
}

by.data.frame <- function(data, INDICES, FUN, ..., simplify = TRUE)
{
    if(inherits(INDICES, "formula"))
        INDICES <- .formula2varlist(INDICES, data)
    if(!is.list(INDICES)) { # record the names for print.by
        IND <- list(INDICES)
        names(IND) <- deparse(substitute(INDICES))[1L]
    } else IND <- INDICES
    FUNx <- function(x) FUN(data[x,, drop=FALSE], ...) # (PR#10506)
    nd <- nrow(data) # so 'data' is not substitute()d below
    structure(eval(substitute(tapply(seq_len(nd), IND, FUNx,
				     simplify = simplify)), data),
	      call = match.call(),
	      class = "by")
}

print.by <- function(x, ..., vsep)
{
    d <- dim(x)
    dn <- dimnames(x)
    dnn <- names(dn)
    if(missing(vsep))
        vsep <- strrep("-", 0.75 * getOption("width"))
    lapply(X = seq_along(x), FUN = function(i, x, vsep, ...) {
        if(i != 1L && !is.null(vsep)) cat(vsep, "\n")
        ii <- i - 1L
        for(j in seq_along(dn)) {
            iii <- ii %% d[j] + 1L; ii <- ii %/% d[j]
            cat(dnn[j], ": ", dn[[j]][iii], "\n", sep = "")
        }
        print(x[[i]], ...)
    } , x, vsep, ...)
    invisible(x)
}

print.listof <- function(x, nl = TRUE, ...) {
    nn <- names(x)
    ll <- length(x)
    if (length(nn) != ll)
        nn <- paste("Component", seq.int(ll))
    for (i in seq_len(ll)) {
        cat(nn[i], if (nl) ":\n" else ": ")
        print(x[[i]], ...)
        if (nl)
            cat("\n")
    }
    invisible(x)
}

print.Dlist <- function(x, ...) {
    if (!is.list(x) && !is.matrix(x) && is.null(names(x)))
        return(NextMethod())
    cat(formatDL(x, ...), sep = "\n")
    invisible(x)
}

print.connection <- function(x, ...) {
    usumm <- tryCatch(unlist(summary(x)), error = function(e) {})
    if (is.null(usumm)) {
        cl <- oldClass(x)
        cl <- cl[cl != "connection"]
        cat("A connection, ", if (length(cl))
            paste0("specifically, ", paste(sQuote(cl), collapse = ", "), ", "),
            "but invalid.\n", sep = "")
    }
    else {
        cat("A connection with")
        print(cbind(` ` = usumm), ...)
    }
    invisible(x)
}

format.packageInfo <- function(x, ...) {
    if (!inherits(x, "packageInfo"))
        stop("wrong class")
    vignetteMsg <- gettextf(
        "Further information is available in the following vignettes in directory %s:",
        sQuote(file.path(x$path, "doc")))
    headers <- sprintf("\n%s\n", c(gettext("Description:"), gettext("Index:"),
        paste(strwrap(vignetteMsg), collapse = "\n")))
    formatDocEntry <- function(entry) {
        if (is.list(entry) || is.matrix(entry))
            formatDL(entry, style = "list")
        else entry
    }
    c(gettextf("\n\t\tInformation on package %s", sQuote(x$name)),
      unlist(lapply(which(!vapply(x$info, is.null, NA)), function(i)
          c(headers[i], formatDocEntry(x$info[[i]])))))
}

print.packageInfo <- function(x, ...) {
    outFile <- tempfile("RpackageInfo")
    writeLines(format(x), outFile)
    file.show(outFile, delete.file = TRUE,
              title = gettextf("Documentation for package %s", sQuote(x$name)))
    invisible(x)
}

print.DLLInfo <- function(x, ...) {
    tmp <- as.data.frame.list(x[c("name", "path", "dynamicLookup")])
    names(tmp) <- c("DLL name", "Filename", "Dynamic lookup")
    write.dcf(tmp, ...)
    invisible(x)
}

print.DLLInfoList <- function(x, ...) {
    if (length(x)) {
        m <- data.frame(
            Filename = vapply(x, `[[`, "", "path"),
            `Dynamic Lookup` = vapply(x, `[[`, NA, "dynamicLookup"))
        print(m, ...)
    }
    invisible(x)
}

print.DLLRegisteredRoutines <- function(x, ...) {
    n <- lengths(x)
    x <- x[n > 0]
    n <- max(n)
    d <- list()
    for (id in names(x)) {
        d[[id]] <- rep.int("", n)
        names <- vapply(x[[id]], `[[`, "", "name")
        if (length(names))
            d[[id]][seq_along(names)] <- names
        d[[paste(id, "numParameters")]] <- rep.int("", n)
        names <- vapply(x[[id]], `[[`, 0L, "numParameters")
        if (length(names))
            d[[paste(id, "numParameters")]][seq_along(names)] <- names
    }
    print(as.data.frame(d), ...)
    invisible(x)
}

print.NativeRoutineList <- function(x, ...) {
    if (length(x)) {
        m <- data.frame(
            numParameters = vapply(x, `[[`, 0L, "numParameters"),
            row.names = vapply(x, `[[`, "", "name"))
        print(m, ...)
    }
    invisible(x)
}
