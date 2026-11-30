# GNU's utf8 lattice exactly — the codepoint arrangements converting
# exactly as the UTF-8 encoding arranges.
utf8ToInt <- function(x) {
    if (!nzchar(x)) return(integer(0))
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
intToUtf8 <- function(x, multiple = FALSE) {
    enc_one <- function(cp) {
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
        return(vapply(as.integer(x), enc_one, character(1)))
    }
    paste(vapply(as.integer(x), enc_one, character(1)), collapse = "")
}
