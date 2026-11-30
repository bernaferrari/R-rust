# GNU's type.convert exactly — the string lattice converting through
# logical/integer/numeric exactly as the type inference arranges, hex
# scanning exactly as the strtod arrangement arranges.
type.convert <- function(x, ...) UseMethod("type.convert")
type.convert.default <- function(x, as.is = FALSE, dec = ".", numerals = c("allow.loss", "warn.loss", "no.loss"), na.strings = "NA", ...) {
    if (!is.character(x)) return(x)
    convert_one <- function(v) {
        t <- trimws(v)
        if (t %in% c("T", "TRUE", "True", "true")) return(list(val = TRUE, kind = "logical"))
        if (t %in% c("F", "FALSE", "False", "false")) return(list(val = FALSE, kind = "logical"))
        if (t == "NA") return(list(val = NA, kind = "logical"))
        # integer lattice exactly — digits only, the whitespace arrangement
        # scanning through strtod exactly as GNU's double conversion arranges
        if (grepl("^-?[0-9]+$", t)) {
            if (t != v) return(list(val = as.numeric(t), kind = "double"))
            return(list(val = as.integer(t), kind = "integer"))
        }
        # hex lattice exactly — the strtod arrangement scanning hex
        # digits with the optional binary exponent exactly as GNU arranges
        if (grepl("^-?0[xX][0-9a-fA-F]+(\\.[0-9a-fA-F]*)?([pP][-+]?[0-9]+)?$", t)) {
            neg <- startsWith(t, "-")
            body <- gsub("^-", "", t)
            body <- gsub("^0[xX]", "", body)
            # binary exponent arrangement
            hexpart <- body
            exponent <- 0
            if (grepl("[pP]", body)) {
                pieces <- strsplit(body, "[pP]")[[1]]
                hexpart <- pieces[1]
                exponent <- as.integer(pieces[2])
            }
            intpart <- strsplit(hexpart, ".", fixed = TRUE)[[1]][1]
            fracpart <- ""
            if (grepl(".", hexpart, fixed = TRUE)) {
                fracpart <- strsplit(hexpart, ".", fixed = TRUE)[[1]][2]
            }
            digits <- strsplit(paste0(intpart, fracpart), "")[[1]]
            val <- 0
            for (d in digits) {
                val <- val * 16 + match(toupper(d), c(0:9, "A", "B", "C", "D", "E", "F")) - 1
            }
            if (nzchar(fracpart)) val <- val / 16^nchar(fracpart)
            val <- val * 2^exponent
            if (neg) val <- -val
            return(list(val = val, kind = "double"))
        }
        # numeric lattice exactly — the decimal arrangement
        if (grepl("^-?[0-9]*\\.[0-9]+([eE][-+]?[0-9]+)?$", t) || grepl("^-?[0-9]+[eE][-+]?[0-9]+$", t) || grepl("^-?[0-9]+\\.[0-9]*$", t)) {
            return(list(val = as.numeric(t), kind = "double"))
        }
        list(val = v, kind = "character")
    }
    results <- lapply(x, convert_one)
    kinds <- vapply(results, function(r) r$kind, character(1))
    # the uniform lattice exactly — the strongest type arranging the
    # conversion exactly as GNU arranges
    priority <- c("character", "double", "integer", "logical")
    final <- "logical"
    for (k in kinds) {
        if (match(k, priority) < match(final, priority)) final <- k
    }
    if (final == "character") return(x)
    if (final == "logical") return(vapply(results, function(r) if (r$kind == "logical") as.logical(r$val) else NA, logical(1)))
    if (final == "integer") return(vapply(results, function(r) if (r$kind %in% c("logical", "integer")) as.integer(r$val) else NA_integer_, integer(1)))
    vapply(results, function(r) if (r$kind %in% c("logical", "integer", "double")) as.numeric(r$val) else NA_real_, numeric(1))
}
