Filter <- function(f, x) {
    f <- match.fun(f)
    z <- unlist(lapply(x, f))
    if (is.null(z)) return(x[integer()])
    x[which(as.logical(z))]
}


# GNU's Negate/Position/Find exactly as base/R/funprog.R defines them.
Negate <-
function(f)
{
    f <- match.fun(f) # effectively force f, avoid lazy eval.
    function(...) ! f(...)
}

Position <-
function(f, x, right = FALSE, nomatch = NA_integer_)
{
    f <- match.fun(f)

    ind <- if(right) rev(seq_along(x)) else seq_along(x)

    for(i in ind)
        if(f(x[[i]]))
            return(i)

    nomatch
}

Find <-
function(f, x, right = FALSE, nomatch = NULL)
{
    f <- match.fun(f)
    if((pos <- Position(f, x, right, nomatch = 0L)) > 0L)
        x[[pos]]
    else
        nomatch
}

Compose <-
function(...)
{
    funs <- lapply(list(...), match.fun)
    if(!length(funs))
        stop("No functions specified")
    function(...)
        Reduce(function(e, f) f(e), funs[-1L], funs[[1L]](...))
}

Funcall <-
function(f, ...)
    f(...)

Partial <-
function(f, ...)
{
    f <- match.fun(f)
    args <- list(...)
    function(...) {
        do.call(f, c(args, list(...)))
    }
}

# GNU's mtfrm generic and methods exactly as base/R/match.R defines them.
mtfrm <- function(x)
    UseMethod("mtfrm")

mtfrm.default <- function(x) {
    if(length(y <- as.character(x)) != length(x))
        stop("cannot mtfrm")
    y
}

mtfrm.Date <- # <- for speed
mtfrm.POSIXct <-
mtfrm.POSIXlt <- function(x) as.vector(x, "any")

# GNU's nullfile exactly as base/R/connections.R defines it.
nullfile <- function()
    if (.Platform$OS.type == "windows") "nul:" else "/dev/null"

# GNU base/R/files.R
file.mode  <- function(...) file.info(..., extra_cols = FALSE)$mode
file.mtime <- function(...) file.info(..., extra_cols = FALSE)$mtime
file.size  <- function(...) file.info(..., extra_cols = FALSE)$size


file.access <- function(names, mode = 0)
{
    res <- .Internal(file.access(names, mode))
    names(res) <- names
    res
}

Sys.readlink <- function(paths)
    .Internal(Sys.readlink(paths))
