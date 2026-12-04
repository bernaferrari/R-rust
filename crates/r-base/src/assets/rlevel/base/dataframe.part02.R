# GNU's .set_row_names exactly as the compact row-name arrangement arranges.
.set_row_names <- function(n) {
    if (n <= 0) integer(0) else c(NA_integer_, -as.integer(n))
}


# GNU's Math.data.frame exactly as base arranges — group math applies
# columnwise through .Generic only when every column is numeric-alike,
# preserving the frame's shape and attributes through the x[] replacement.
Math.data.frame <- function(x, ...)
{
    mode.ok <- vapply(x, function(x) is.numeric(x) || is.logical(x) || is.complex(x), NA)
    if (all(mode.ok)) {
        x[] <- lapply(X = x, FUN = .Generic, ...)
        return(x)
    }
    else {
        vnames <- names(x)
        if (is.null(vnames)) vnames <- seq_along(x)
        stop("non-numeric-alike variable(s) in data frame: ",
             paste(vnames[!mode.ok], collapse = ", "))
    }
}
