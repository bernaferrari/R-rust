# GNU's stack exactly — the list columns concatenating exactly as the
# indicator arrangement arranges.
stack <- function(x, ...) {
    if (is.list(x) && !is.data.frame(x)) {
        vals <- unlist(x, use.names = FALSE)
        ind <- factor(rep(names(x), lengths(x)), levels = names(x))
        return(data.frame(values = vals, ind = ind))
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
