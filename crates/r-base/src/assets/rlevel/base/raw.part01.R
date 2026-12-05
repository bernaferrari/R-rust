# GNU's utf8 lattice exactly — the codepoint arrangements converting
# exactly as the UTF-8 encoding arranges.
utf8ToInt <- function(x) {
    if (length(x) != 1L) {
        if (length(x) == 0L)
            stop("argument must be a character vector of length 1")
        warning("argument should be a character vector of length 1\nall but the first element will be ignored")
        x <- x[1]
    }
    if (is.na(x)) return(NA_integer_)
    if (!nzchar(x)) return(integer(0))
    ## GNU validates the complete byte string before decoding: overlong
    ## forms, surrogates, out-of-range sequences and truncated or isolated
    ## continuation bytes all answer NA rather than decoding partially.
    if (!validUTF8(x)) return(NA_integer_)
    bytes <- charToRaw(x)
    out <- integer(0)
    i <- 1
    while (i <= length(bytes)) {
        b <- as.integer(bytes[i])
        if (b < 128) {
            out <- c(out, b)
            i <- i + 1
        } else if (b < 224) {
            out <- c(out, (b - 192) * 64 + as.integer(bytes[i + 1]) - 128)
            i <- i + 2
        } else if (b < 240) {
            out <- c(out, (b - 224) * 4096 + (as.integer(bytes[i + 1]) - 128) * 64 + as.integer(bytes[i + 2]) - 128)
            i <- i + 3
        } else {
            out <- c(out, (b - 240) * 262144 + (as.integer(bytes[i + 1]) - 128) * 4096 + (as.integer(bytes[i + 2]) - 128) * 64 + as.integer(bytes[i + 3]) - 128)
            i <- i + 4
        }
    }
    as.integer(out)
}
intToUtf8 <- function(x, multiple = FALSE, allow_surrogate_pairs = FALSE) {
    enc_one <- function(cp) {
        if (is.na(cp) || cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF))
            return(NA_character_)
        if (cp < 128) {
            rawToChar(as.raw(cp))
        } else if (cp < 2048) {
            rawToChar(as.raw(c(192 + cp %/% 64, 128 + cp %% 64)))
        } else if (cp < 65536) {
            rawToChar(as.raw(c(224 + cp %/% 4096, 128 + (cp %/% 64) %% 64, 128 + cp %% 64)))
        } else {
            rawToChar(as.raw(c(240 + cp %/% 262144, 128 + (cp %/% 4096) %% 64, 128 + (cp %/% 64) %% 64, 128 + cp %% 64)))
        }
    }
    if (multiple) {
        if (allow_surrogate_pairs)
            warning("allow_surrogate_pairs = TRUE is incompatible with multiple = TRUE and will be ignored")
        return(vapply(as.integer(x), enc_one, character(1)))
    }
    xs <- as.integer(x)
    ## GNU's single-string mode: surrogate pairs combine when the flag
    ## allows exactly as utf8.c arranges, and any invalid scalar voids
    ## the whole string.
    cps <- xs
    if (allow_surrogate_pairs && length(cps) >= 2) {
        out <- integer(0)
        i <- 1L
        while (i <= length(cps)) {
            cp <- cps[i]
            if (!is.na(cp) && cp >= 0xD800 && cp <= 0xDBFF &&
                i < length(cps) && !is.na(cps[i + 1]) &&
                cps[i + 1] >= 0xDC00 && cps[i + 1] <= 0xDFFF) {
                out <- c(out, 0x10000 + (cp - 0xD800) * 1024 + (cps[i + 1] - 0xDC00))
                i <- i + 2L
            } else {
                out <- c(out, cp)
                i <- i + 1L
            }
        }
        cps <- out
    }
    pieces <- vapply(cps, enc_one, character(1))
    if (any(is.na(pieces))) return(NA_character_)
    paste(pieces, collapse = "")
}
