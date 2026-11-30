Filter <- function(f, x) {
    f <- match.fun(f)
    z <- unlist(lapply(x, f))
    if (is.null(z)) return(x[integer()])
    x[which(as.logical(z))]
}

