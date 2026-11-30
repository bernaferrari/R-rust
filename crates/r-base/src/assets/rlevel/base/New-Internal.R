## GNU's encodeString exactly — elements wrap in the quote character,
## embedded control characters escaping through the backslash lattice.
encodeString <- function(x, width = 0, quote = "", na.encode = TRUE,
                         justify = c("left", "right", "centre", "none")) {
    justify <- match.arg(justify)
    ## GNU's escape lattice exactly — control characters and backslashes
    ## encoding as their escaped arrangements exactly as the lattice
    ## arranges, the encoding riding every element whether quoted or not.
    encode_one <- function(v) {
        chars <- strsplit(v, "", fixed = TRUE)[[1]]
        out <- character(0)
        for (ch in chars) {
            code <- utf8ToInt(ch)
            out <- c(out, if (ch == "\\") "\\\\"
                          else if (ch == "\n") "\\n"
                          else if (ch == "\t") "\\t"
                          else if (ch == "\r") "\\r"
                          else if (ch == "\a") "\\a"
                          else if (ch == "\b") "\\b"
                          else if (ch == "\f") "\\f"
                          else if (ch == "\v") "\\v"
                          else if (!is.na(code) && code < 32) sprintf("\\%03o", code)
                          else ch)
        }
        paste0(out, collapse = "")
    }
    out <- character(length(x))
    for (i in seq_along(x)) {
        v <- x[i]
        if (is.na(v)) {
            ## GNU's NA lattice exactly — na.encode rendering the angle
            ## arrangement exactly as the method arranges.
            ## GNU's missing lattice exactly — na.encode FALSE propagating
            ## the missingness exactly as the arrangement arranges.
            out[i] <- if (na.encode) "<NA>" else NA_character_
        } else {
            body <- encode_one(v)
            out[i] <- if (nzchar(quote)) paste0(quote, body, quote) else body
        }
    }
    ## width is a minimum field width: NA selects the maximum encoded
    ## width, width = 0 never justifies.
    w <- width
    if (is.na(w)) {
        w <- 0L
        for (nc in nchar(out, type = "width")) if (!is.na(nc) && nc > w) w <- nc
    }
    if (justify != "none" && w > 0) {
        for (i in seq_along(out)) {
            if (is.na(out[i])) next
            pad <- w - nchar(out[i], type = "width")
            if (pad > 0) {
                out[i] <- switch(justify,
                    right = paste0(strrep(" ", pad), out[i]),
                    centre = {
                        lp <- pad %/% 2
                        paste0(strrep(" ", lp), out[i], strrep(" ", pad - lp))
                    },
                    paste0(out[i], strrep(" ", pad)))
            }
        }
    }
    out
}

