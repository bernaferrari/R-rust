make.unique <- function(names, sep = ".") {
    ## GNU's arrangement exactly — duplicates numbering from 1 in order
    ## of occurrence exactly as make.unique arranges.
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

