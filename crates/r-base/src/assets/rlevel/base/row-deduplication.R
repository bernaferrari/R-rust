unique <- function(x, incomparables = FALSE, ...) UseMethod("unique")

unique.default <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    .Internal(unique(x, incomparables = incomparables, fromLast = fromLast))
}

unique.data.frame <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables)) stop("incomparables != FALSE is not supported for data frames")
    x[!duplicated.data.frame(x, fromLast = fromLast, ...), , drop = FALSE]
}

duplicated.data.frame <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables)) stop("incomparables != FALSE is not supported for data frames")
    rows <- lapply(seq_len(nrow(x)), function(i) {
        lapply(x, function(column) {
            if (is.matrix(column)) unname(column[i, , drop = FALSE])
            else if (is.list(column)) column[[i]]
            else unname(column[i])
        })
    })
    .Internal(duplicated(rows, fromLast = fromLast))
}

duplicated <- function(x, incomparables = FALSE, ...) UseMethod("duplicated")

duplicated.default <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    dots <- list(...)
    if(is.matrix(x) && !is.null(dots$MARGIN))
        return(duplicated.matrix(x, incomparables = incomparables,
                                 MARGIN = dots$MARGIN, fromLast = fromLast))
    .Internal(duplicated(x, incomparables = incomparables, fromLast = fromLast))
}

duplicated.matrix <- duplicated.array <- function(x, incomparables = FALSE,
                                                  MARGIN = 1L, fromLast = FALSE, ...) {
    if(!isFALSE(incomparables)) stop("incomparables != FALSE is not supported for matrices")
    dx <- dim(x)
    ndim <- length(dx)
    if(any(MARGIN > ndim))
        stop("MARGIN is invalid for dim")
    temp <- if((ndim > 1L) && (prod(dx[-MARGIN]) > 1L))
        asplit(x, MARGIN, TRUE)
    else x
    res <- duplicated.default(temp, fromLast = fromLast, ...)
    dim(res) <- dim(temp)
    dimnames(res) <- dimnames(temp)
    res
}
