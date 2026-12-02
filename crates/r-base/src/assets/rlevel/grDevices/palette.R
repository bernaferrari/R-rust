palette <- function(value) {
    if (missing(value)) return(.Call(C_palette, character()))
    if (length(value) == 1L && value != "default") {
        n <- palette.match(value)
        if (!is.na(n)) value <- .palette_colors_hex[[n]]
    }
    invisible(.Call(C_palette, value))
}
