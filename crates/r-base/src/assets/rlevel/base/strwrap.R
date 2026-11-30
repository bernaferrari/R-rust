## GNU's strtrim exactly as the width-accumulation arrangement trims:
## characters append while the cumulative display width fits, zero-width
## combining forms never counting against the budget. Bytes-encoded
## elements hit the translation barrier exactly as the error arranges.
strtrim <- function(x, width) {
    ## GNU's coercion exactly — non-character input converts through the
    ## character channel before trimming, factors reading their labels.
    if (!is.character(x)) x <- as.character(x)
    ## GNU's width validation exactly — missing, negative, or
    ## non-conforming lengths are the invalid-width error, recycling
    ## never applying.
    if (any(is.na(width)) || any(width < 0)) stop("invalid 'width' argument")
    if (length(width) != 1L && length(width) != length(x)) stop("invalid 'width' argument")
    source_attrs <- attributes(x)
    n <- max(length(x), length(width))
    width <- rep_len(width, n)
    x <- rep_len(x, n)
    out <- character(n)
    for (i in seq_len(n)) {
        xi <- x[i]
        w <- width[i]
        if (Encoding(xi) == "bytes" && !is.na(xi)) {
            stop('translating strings with "bytes" encoding is not allowed')
        }
        if (is.na(xi) || is.na(w)) {
            out[i] <- NA_character_
            next
        }
        chars <- strsplit(xi, "", fixed = TRUE)[[1]]
        acc <- 0
        keep <- character(0)
        for (ch in chars) {
            cw <- nchar(ch, type = "width")
            ## GNU's control arrangement exactly — control characters
            ## occupy no display width in the trim accumulation.
            if (as.numeric(charToRaw(ch))[1] < 32) cw <- 0
            if (cw == 0) {
                keep <- c(keep, ch)
            } else if (acc + cw <= w) {
                acc <- acc + cw
                keep <- c(keep, ch)
            } else {
                break
            }
        }
        out[i] <- paste0(keep, collapse = "")
    }
    for (a in names(source_attrs)) {
        attr(out, a) <- source_attrs[[a]]
    }
    out
}

