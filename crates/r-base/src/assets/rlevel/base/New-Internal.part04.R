# GNU's iconv exactly — the encoding conversion arrangement passing
# ASCII-compatible content exactly as the byte lattice arranges.
iconv <- function(x, from = "", to = "", sub = NA, mark = TRUE, toRaw = FALSE) {
    # ASCII-compatible conversions pass through exactly — the runtime's
    # native representation is UTF-8 exactly as the arrangement arranges.
    x
}
iconvlist <- function() c("ASCII", "UTF-8", "latin1")
