## GNU's ave exactly — the split-apply-projection arrangement riding
## group interactions exactly as the arrangement arranges.
ave <- function(x, ..., FUN = mean) {
    groupers <- list(...)
    if (length(groupers) == 0) {
        x[] <- FUN(x)
        return(x)
    }
    keys <- do.call(paste, c(groupers, list(sep = "\x01")))
    out <- x
    for (k in unique(keys)) {
        idx <- which(keys == k)
        out[idx] <- FUN(x[idx])
    }
    out
}

