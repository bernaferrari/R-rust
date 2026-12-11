make.unique <- function(names, sep = ".") {
    if (!is.character(names)) stop("'names' must be a character vector")
    if (!is.character(sep) || length(sep) != 1L) stop("'sep' must be a character string")
    seen <- character(0)
    out <- names
    for (i in seq_along(names)) {
        n <- names[i]
        if (n %in% seen) {
            k <- 1
            while (paste0(n, sep, k) %in% c(seen, names)) k <- k + 1
            out[i] <- paste0(n, sep, k)
        }
        seen <- c(seen, out[i])
    }
    out
}

