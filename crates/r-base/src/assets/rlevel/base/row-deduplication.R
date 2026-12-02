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
    .Internal(duplicated(x, incomparables = incomparables, fromLast = fromLast))
}
