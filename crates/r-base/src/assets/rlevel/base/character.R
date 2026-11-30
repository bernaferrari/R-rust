## GNU's substr replacement exactly — byte-coordinate surgery for
## bytes-encoded elements through the raw channel, character-coordinate
## replacement otherwise, the encoding and attributes riding through.
`substr<-` <- function(x, start, stop, value) {
    n <- length(x)
    if (length(value) == 0L) stop("invalid value")
    if (length(start) == 0L || length(stop) == 0L) stop("invalid substring arguments")
    value <- rep_len(value, n)
    enc <- Encoding(x)
    venc <- Encoding(value)
    out <- character(n)
    outenc <- character(n)
    ns <- length(start)
    ne <- length(stop)
    for (i in seq_len(n)) {
        xi <- x[i]
        vi <- value[i]
        s <- start[((i - 1) %% ns) + 1]
        e <- stop[((i - 1) %% ne) + 1]
        vbytes <- !is.na(venc[i]) && venc[i] == "bytes"
        xbytes <- !is.na(enc[i]) && enc[i] == "bytes"
        ## GNU's bytes-translation barrier exactly — a bytes-encoded
        ## replacement cannot mix into a non-bytes target.
        if (vbytes && !xbytes) stop('translating strings with "bytes" encoding is not allowed')
        byte_mode <- xbytes || vbytes
        if (is.na(s) || is.na(e) || is.na(xi) || is.na(vi)) {
            out[i] <- NA_character_
            outenc[i] <- "unknown"
            next
        }
        if (byte_mode) {
            bytes <- as.numeric(charToRaw(xi))
            vb <- as.numeric(charToRaw(vi))
            len <- length(bytes)
            inenc <- enc[i]
            if (s > len) {
                ## GNU's beyond-end arrangement exactly — the element
                ## rides through untouched.
                out[i] <- xi
                outenc[i] <- inenc
                next
            }
            lo <- max(1, s)
            nrepl <- min(length(vb), e - lo + 1)
            if (nrepl < 0) nrepl <- 0
            hi <- min(lo + nrepl - 1, len)
            pre <- if (lo > 1) bytes[1:(lo - 1)] else numeric(0)
            post <- if (hi < len) bytes[(hi + 1):len] else numeric(0)
            joined <- as.raw(c(pre, vb, post))
            out[i] <- rawToChar(joined)
            outenc[i] <- if (inenc == "bytes") "bytes" else if (any(as.numeric(joined) >= 128)) "UTF-8" else "unknown"
        } else {
            chars <- strsplit(xi, "", fixed = TRUE)[[1]]
            len <- length(chars)
            if (s > len) {
                out[i] <- xi
                outenc[i] <- "unknown"
                next
            }
            lo <- max(1, s)
            vchars <- strsplit(vi, "", fixed = TRUE)[[1]]
            nrepl <- min(length(vchars), e - lo + 1)
            if (nrepl < 0) nrepl <- 0
            hi <- min(lo + nrepl - 1, len)
            pre <- if (lo > 1) paste0(chars[1:(lo - 1)], collapse = "") else ""
            post <- if (hi < len) paste0(chars[(hi + 1):len], collapse = "") else ""
            out[i] <- paste0(pre, vi, post)
            outenc[i] <- Encoding(out[i])
        }
    }
    result <- out
    if (any(outenc == "bytes")) Encoding(result) <- outenc
    for (a in names(attributes(x))) {
        attr(result, a) <- attr(x, a)
    }
    result
}
`substring<-` <- function(text, first, last = 1000000L, value) `substr<-`(text, first, last, value)

