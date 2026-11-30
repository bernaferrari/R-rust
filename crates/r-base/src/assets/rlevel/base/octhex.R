# GNU's hexmode/octmode lattice exactly — the integer arrangement with
# the formatting override exactly as the mode classes arrange.
as.hexmode <- function(x) structure(as.integer(x), class = "hexmode")
as.octmode <- function(x) structure(as.integer(x), class = "octmode")
## GNU's character coercion methods exactly — hexmode and octmode
## coercing through their format arrangements exactly as the methods.
as.character.hexmode <- function(x, ...) {
    ## GNU's arrangement exactly — unpadded lowercase hex exactly as
    ## the sprintf lattice arranges, missingness propagating exactly.
    ans <- rep_len(NA_character_, length(x))
    notNA <- !is.na(x)
    ans[notNA] <- sprintf("%x", as.integer(x[notNA]))
    ans
}
as.character.octmode <- function(x, ...) {
    ans <- rep_len(NA_character_, length(x))
    notNA <- !is.na(x)
    ans[notNA] <- sprintf("%o", as.integer(x[notNA]))
    ans
}
format.hexmode <- function(x, ...) {
    # GNU's arrangement exactly — lowercase unprefixed hex padded to the
    # vector's maximum width exactly as the field arrangement arranges.
    raw_hex <- vapply(as.integer(x), function(v) if (is.na(v)) "NA" else .int_to_hex(v), character(1))
    w <- max(nchar(raw_hex))
    vapply(raw_hex, function(h) if (h == "NA") h else paste0(paste(rep("0", w - nchar(h)), collapse = ""), h), character(1))
}
.int_to_hex <- function(v) {
    if (v == 0) return("0")
    u <- if (v < 0) v + 4294967296 else as.numeric(v)
    digits <- "0123456789abcdef"
    out <- ""
    while (u > 0) {
        d <- u %% 16
        out <- paste0(substr(digits, d + 1, d + 1), out)
        u <- u %/% 16
    }
    out
}
.int_to_oct <- function(v) {
    if (v == 0) return("0")
    u <- if (v < 0) v + 4294967296 else as.numeric(v)
    digits <- "01234567"
    out <- ""
    while (u > 0) {
        d <- u %% 8
        out <- paste0(substr(digits, d + 1, d + 1), out)
        u <- u %/% 8
    }
    out
}
format.octmode <- function(x, ...) {
    raw_oct <- vapply(as.integer(x), function(v) if (is.na(v)) "NA" else .int_to_oct(v), character(1))
    w <- max(nchar(raw_oct))
    vapply(raw_oct, function(h) if (h == "NA") h else paste0(paste(rep("0", w - nchar(h)), collapse = ""), h), character(1))
}
