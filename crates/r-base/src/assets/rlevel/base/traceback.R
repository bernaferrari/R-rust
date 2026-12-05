.traceback <- function(x = NULL,
                       max.lines = getOption("traceback.max.lines",
                                             getOption("deparse.max.lines", -1L)))
{
    stopifnot(length(max.lines) <= 1)
    .is.positive.intlike <- function(x)
        is.numeric(x) && length(x) == 1L && !is.na(x) && as.integer(x) >= 0L

    if (int.x <- .is.positive.intlike(x))
        x <- .Internal(traceback(x))
    if (int.x || (is.null(x) && !is.null(x <- get0(".Traceback", envir = baseenv()))) ||
        is.pairlist(x) || is.list(x))
    {
        valid.max.lines <- .is.positive.intlike(max.lines)
        nlines <- if (valid.max.lines) max.lines + 1L else max.lines
        for (i in seq_along(x)) {
            srcref <- attr(x[[i]], "srcref")
            if (typeof(x[[i]]) == "language")
                x[[i]] <- deparse(x[[i]], nlines = nlines)
            if (valid.max.lines && length(x[[i]]) > max.lines) {
                x[[i]] <- x[[i]][seq_len(max.lines)]
                attr(x[[i]], "truncated") <- TRUE
            }
            attr(x[[i]], "srcref") <- srcref
        }
    }
    x
}

traceback <- function(x = NULL,
                      max.lines = getOption("traceback.max.lines",
                                            getOption("deparse.max.lines", -1L)))
{
    n <- length(x <- .traceback(x, max.lines = max.lines))
    if (n == 0L)
        cat(gettext("No traceback available"), "\n")
    else {
        for (i in 1L:n) {
            xi <- x[[i]]
            label <- paste0(n - i + 1L, ": ")
            m <- length(xi)
            srcloc <- if (!is.null(srcref <- attr(xi, "srcref"))) {
                srcfile <- attr(srcref, "srcfile")
                if (!is.null(srcfile) && !is.null(srcfile$filename))
                    paste0(" at ", basename(srcfile$filename), "#", srcref[1L])
            }
            if (isTRUE(attr(xi, "truncated"))) {
                xi <- c(xi, " ...")
                m <- length(xi)
            }
            if (!is.null(srcloc)) {
                xi[m] <- paste0(xi[m], srcloc)
            }
            if (m > 1)
                label <- c(label, rep(substr("          ", 1L,
                                             nchar(label, type = "w")),
                                      m - 1L))
            cat(paste0(label, xi), sep = "\n")
        }
    }
    invisible(x)
}
