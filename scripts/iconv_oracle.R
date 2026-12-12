# Print raw bytes so invalid Unicode is never interpreted by the log transport.
cat("iconv-platform", R.version$platform, extSoftVersion()[["iconv"]], "\n")
hex <- function(x) {
    if (is.null(x)) return("NULL")
    if (!length(x)) return("-")
    paste(as.character(x), collapse = "")
}
# Build wire values from two unsigned halves; do not coerce the high bit
# through signed R integers or assume the host byte order.
wire <- function(high, low) as.raw(c(high %/% 256, high %% 256, low %/% 256, low %% 256))
units <- list(
    wire(0, 65), wire(0, 0xd7ff), wire(0, 0xd800), wire(0, 0xdfff),
    wire(0, 0xe000), wire(0, 0xfffe), wire(0, 0xffff), wire(1, 0),
    wire(0x10, 0xffff), wire(0x11, 0), wire(0x1f, 0xffff), wire(0x20, 0),
    wire(0x3ff, 0xffff), wire(0x400, 0), wire(0x7fff, 0xffff),
    wire(0x8000, 0), wire(0x8000, 65), wire(0x8000, 0xd800),
    wire(0xffff, 0xffff)
)
cat("iconv-wire", vapply(units, hex, ""), "mixed", "partial", "\n")
for (endian in c("LE", "BE")) {
    input <- if (endian == "LE") lapply(units, rev) else units
    input <- c(input, list(c(input[[1]], input[[10]], input[[8]]),
                           c(input[[1]], as.raw(c(0xaa, 0xbb, 0xcc)))))
    from <- paste0("UTF-32", endian)
    for (to in c("UTF-16LE", "UTF-16BE", "UTF-32LE", "UTF-32BE", "UTF-8")) {
        for (sub in c(NA_character_, "", "?", "byte")) {
            values <- iconv(input, from = from, to = to, sub = sub, toRaw = TRUE)
            cat("iconv-bytes", from, to, if (identical(sub, "")) "drop" else sub,
                vapply(values, hex, ""), "\n")
        }
    }
}
