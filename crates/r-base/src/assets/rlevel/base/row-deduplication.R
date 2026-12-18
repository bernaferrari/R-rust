unique <- function(x, incomparables = FALSE, ...) UseMethod("unique")

unique.default <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    .Internal(unique(x, incomparables = incomparables, fromLast = fromLast))
}

unique.data.frame <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables)) .NotYetUsed("incomparables != FALSE")
    x[!duplicated(x, fromLast = fromLast, ...), , drop = FALSE]
}

unique.matrix <- unique.array <- function(x, incomparables = FALSE, MARGIN = 1, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables))
        .NotYetUsed("incomparables != FALSE")
    dx <- dim(x)
    ndim <- length(dx)
    if (length(MARGIN) != 1L || (MARGIN > ndim))
        stop(gettextf("MARGIN = %s is invalid for dim = %s",
            paste(MARGIN, collapse = ","), paste(dx, collapse = ",")),
            domain = NA)
    temp <- if ((ndim > 1L) && (prod(dx[-MARGIN]) > 1L))
        asplit(x, MARGIN, TRUE)
    else x
    args <- rep(alist(a = ), ndim)
    names(args) <- NULL
    args[[MARGIN]] <- !duplicated.default(temp, fromLast = fromLast, ...)
    do.call(`[`, c(list(x), args, list(drop = FALSE)))
}

# Compare typed cells directly. Formatting would merge neighboring doubles
# and ambiguous delimiters, and can lose the offset of repeated local times.
.dataFrameRows <- function(x) {
    lapply(seq_len(nrow(x)), function(i) {
        lapply(x, function(column) {
            if (is.matrix(column)) unname(column[i, , drop = FALSE])
            else if (is.list(column)) column[[i]]
            else unname(column[i])
        })
    })
}

duplicated.data.frame <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables)) .NotYetUsed("incomparables != FALSE")
    if (!length(x)) return(duplicated(logical(nrow(x))))
    .Internal(duplicated(.dataFrameRows(x), fromLast = fromLast))
}

anyDuplicated <- function(x, incomparables = FALSE, ...) UseMethod("anyDuplicated")

anyDuplicated.default <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    .Internal(anyDuplicated(x, incomparables = incomparables, fromLast = fromLast))
}

anyDuplicated.data.frame <- function(x, incomparables = FALSE, fromLast = FALSE, ...) {
    if (!isFALSE(incomparables)) .NotYetUsed("incomparables != FALSE")
    if (!length(x)) return(0L)
    .Internal(anyDuplicated(.dataFrameRows(x), fromLast = fromLast))
}

anyDuplicated.matrix <- anyDuplicated.array <-
    function(x, incomparables = FALSE, MARGIN = 1L, fromLast = FALSE, ...) {
        if (!isFALSE(incomparables)) .NotYetUsed("incomparables != FALSE")
        dx <- dim(x)
        if (any(MARGIN > length(dx)))
            stop(sprintf("MARGIN = %s is invalid for dim = %s",
                         paste(MARGIN, collapse = ","), paste(dx, collapse = ",")))
        if (length(dx) > 1L && prod(dx[-MARGIN]) > 1L)
            x <- asplit(x, MARGIN, TRUE)
        anyDuplicated.default(x, fromLast = fromLast)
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
