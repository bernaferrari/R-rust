#  File src/library/base/R/warnings.R
#  Part of the R package, https://www.R-project.org
#
#  Copyright (C) 1995-2026 The R Core Team
#
#  This program is free software; you can redistribute it and/or modify
#  it under the terms of the GNU General Public License as published by
#  the Free Software Foundation; either version 2 of the License, or
#  (at your option) any later version.

##' Warn about extraneous arguments in the "..." of its caller.
chkDots <- function(..., which.call = -1, allowed = character(0)) {
    if(nx <- ...length()) {
        if (!is.null(nms <- ...names())) { # otherwise ... all positional args
            stopifnot(is.character(allowed))
            nms <- nms[!(nms %in% allowed)]
            nx <- length(nms)
            if (nx == 0L) return(invisible(NULL))
        }
        msg <- sprintf(ngettext(nx,
                                 "In %s :\n extra argument %s will be disregarded",
                                 "In %s :\n extra arguments %s will be disregarded"),
                        paste(deparse(sys.call(which.call), control=c()), collapse="\n"),
                        paste(sQuote(nms), collapse = ", "))
        warning(warningCondition(msg, class = c("chkDotsWarning", "simpleWarning")))
    }
    invisible(NULL)
}
