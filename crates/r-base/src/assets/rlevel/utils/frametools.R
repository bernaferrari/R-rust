# GNU's stack exactly — the list columns concatenating exactly as the
# indicator arrangement arranges.
stack <- function(x, ...) {
    if (is.data.frame(x) || (is.list(x) && !is.data.frame(x))) {
        keep <- vapply(x, is.vector, NA)
        if(!any(keep)) stop("no vector columns were selected")
        if(!all(keep)) warning("non-vector columns will be ignored")
        x <- x[, keep, drop = FALSE]
        vals <- unlist(unname(x), use.names = FALSE)
        ind <- factor(rep(names(x), lengths(x)), levels = unique(names(x)))
        return(data.frame(values = vals, ind = ind,
                          stringsAsFactors = FALSE))
    }
    x
}
unstack <- function(x, form, ...) {
    if (is.data.frame(x)) {
        ind <- x[[2]]
        vals <- x[[1]]
        out <- split(vals, ind)
        ## GNU's frame lattice exactly — equal-length columns answering a
        ## data.frame exactly as unstack arranges, ragged groups staying
        ## a list exactly as the arrangement.
        lens <- lengths(out)
        if (length(lens) > 0 && length(unique(lens)) == 1) {
            return(as.data.frame(out))
        }
        return(out)
    }
    x
}
