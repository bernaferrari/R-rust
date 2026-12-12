#  File src/library/base/R/as.R
#  Part of the R package, https://www.R-project.org

as.list <- function(x, ...) UseMethod("as.list")

## This if() avoids dispatch on methods for as.vector.
as.list.default <- function(x, ...)
    if (typeof(x) == "list") x else .Internal(as.vector(x, "list"))

as.list.function <- function(x, ...) c(formals(x), list(body(x)))

as.list.data.frame <- function(x, ...) {
    x <- unclass(x)
    attr(x, "row.names") <- NULL
    x
}

as.list.environment <- function(x, all.names = FALSE, sorted = FALSE, ...)
    .Internal(env2list(x, all.names, sorted))

as.list.factor <- function(x, ...)
{
    res <- vector("list", length(x))
    for(i in seq_along(x)) res[[i]] <- x[[i]]
    if(is.null(names(x))) res else `names<-`(res, names(x))
}

as.list.Date <- function(x, ...)
    lapply(unclass(x), .Date, oldClass(x))

as.list.POSIXct <- function(x, ...)
{
    nms <- names(x)
    names(x) <- NULL
    tz <- attr(x, "tzone")
    y <- lapply(unclass(x), function(xx) .POSIXct(xx, tz))
    names(y) <- nms
    y
}

# GNU base/R/datetime.R
as.vector.POSIXlt <- function(x, mode = "any")
    as.vector(as.list(x), mode)

as.list.POSIXlt <- function(x, ...)
{
    pieces <- unclass(unCfillPOSIXlt(x))
    nms <- names(x)
    names(x) <- NULL
    tz <- attr(x, "tzone")
    cl <- oldClass(x)
    n <- length(pieces[["sec"]])
    y <- vector("list", n)
    for(i in seq_len(n)) {
        one <- lapply(pieces, function(comp) comp[[i]])
        names(one) <- names(pieces)
        y[[i]] <- .POSIXlt(one, tz, cl)
    }
    names(y) <- nms
    y
}

as.list.difftime <- function(x, ...) {
    units <- attr(x, "units")
    lapply(unclass(x), function(xx) .difftime(xx, units))
}
