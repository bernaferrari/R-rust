# GNU's type.convert with numerals = c("allow.loss", "warn.loss", "no.loss")
# and as.is factor conversion.
type.convert <- function(x, ...) UseMethod("type.convert")
type.convert.default <- function(x, na.strings = "NA", as.is = FALSE, dec = ".",
                                 numerals = c("allow.loss", "warn.loss", "no.loss"),
                                 tryLogical = TRUE, ...) {
    if (!is.character(x)) return(x)
    if (!identical(numerals, "allow.loss")) numerals <- match.arg(numerals)
    # scan has already applied na.strings in read.table. Convert ordinary
    # decimal columns in bulk, without a list and closure frame per cell.
    # Nine digits always fit an R integer. Leave ambiguous or precision-
    # sensitive inputs to the per-field conversion below.
    if (!length(na.strings) && length(x) && is.null(attributes(x)) && identical(dec, ".")) {
        integers <- .Internal(rportDecimalIntegers(x))
        if (!is.null(integers)) return(integers)
        present <- if (anyNA(x)) x[!is.na(x)] else x
        if (numerals == "allow.loss" && any(grepl("[.eE]", present)) &&
            all(grepl("^[-+]?([0-9]+([.][0-9]*)?|[.][0-9]+)([eE][-+]?[0-9]+)?$", present)))
            return(as.numeric(x))
    }
    loss_detected <- FALSE
    has_loss <- function(str_num, val) {
        if (!is.finite(val)) return(FALSE)
        if (grepl("^[-+]?[0-9]+$", str_num)) {
            s <- sub("^\\+", "", str_num)
            neg <- startsWith(s, "-")
            if (neg) s <- sub("^-", "", s)
            s <- sub("^0+", "", s)
            if (!nzchar(s)) s <- "0"
            canon <- if (neg && s != "0") paste0("-", s) else s
            return(!identical(sprintf("%.0f", val), canon))
        }
        mant <- sub("[eE].*$", "", str_num)
        mant <- sub("^[-+]", "", mant)
        mant <- gsub("\\.", "", mant)
        mant <- sub("^0+", "", mant)
        mant <- sub("0+$", "", mant)
        if (nchar(mant) <= 15L) return(FALSE)
        !identical(format(val, digits = 17L), str_num)
    }
    convert_one <- function(v) {
        if (is.na(v) || v %in% na.strings) return(list(val = NA, kind = "logical"))
        t <- trimws(v)
        if (!nzchar(t)) return(list(val = NA, kind = "logical"))
        if (tryLogical && v %in% c("T", "TRUE")) return(list(val = TRUE, kind = "logical"))
        if (tryLogical && v %in% c("F", "FALSE")) return(list(val = FALSE, kind = "logical"))
        if (t %in% c("Inf", "+Inf", "-Inf", "NaN"))
            return(list(val = as.numeric(t), kind = "double"))
        if (dec != ".") t <- gsub(dec, ".", t, fixed = TRUE)
        if (grepl("^[-+]?[0-9]+$", t)) {
            iv <- suppressWarnings(as.integer(t))
            if (!is.na(iv) && endsWith(v, t)) return(list(val = iv, kind = "integer"))
            dv <- suppressWarnings(as.numeric(t))
            if (!is.na(dv)) {
                if (numerals != "allow.loss" && has_loss(t, dv)) {
                    loss_detected <<- TRUE
                    if (numerals == "no.loss") return(list(val = v, kind = "character"))
                }
                return(list(val = dv, kind = "double"))
            }
        }
        if (grepl("^[-+]?0[xX][0-9a-fA-F]+(\\.[0-9a-fA-F]*)?([pP][-+]?[0-9]+)?$", t)) {
            neg <- startsWith(t, "-")
            body <- sub("^[-+]", "", t)
            body <- sub("^0[xX]", "", body)
            hexpart <- body
            exponent <- 0
            if (grepl("[pP]", body)) {
                pieces <- strsplit(body, "[pP]")[[1L]]
                hexpart <- pieces[1L]
                exponent <- as.integer(pieces[2L])
            }
            intpart <- strsplit(hexpart, ".", fixed = TRUE)[[1L]][1L]
            fracpart <- ""
            if (grepl(".", hexpart, fixed = TRUE)) {
                fracpart <- strsplit(hexpart, ".", fixed = TRUE)[[1L]][2L]
            }
            digits <- strsplit(paste0(intpart, fracpart), "")[[1L]]
            val <- 0
            for (d in digits) {
                val <- val * 16 + match(toupper(d), c(0:9, "A", "B", "C", "D", "E", "F")) - 1
            }
            if (nzchar(fracpart)) val <- val / 16^nchar(fracpart)
            val <- val * 2^exponent
            if (neg) val <- -val
            return(list(val = val, kind = "double"))
        }
        if (grepl("^[-+]?[0-9]*\\.[0-9]+([eE][-+]?[0-9]+)?$", t) ||
            grepl("^[-+]?[0-9]+[eE][-+]?[0-9]+$", t) ||
            grepl("^[-+]?[0-9]+\\.[0-9]*$", t)) {
            dv <- suppressWarnings(as.numeric(t))
            if (!is.na(dv)) {
                if (numerals != "allow.loss" && has_loss(t, dv)) {
                    loss_detected <<- TRUE
                    if (numerals == "no.loss") return(list(val = v, kind = "character"))
                }
                return(list(val = dv, kind = "double"))
            }
        }
        # read.table accepts whitespace before the imaginary component.
        # A bare i has no numeric prefix and remains text.
        if (endsWith(t, "i") && t != "i") {
            token <- sub("[[:space:]]+([+-])", "\\1", t)
            token <- sub("[[:space:]]+([.0-9]|Inf|NaN)", "+\\1", token)
            z <- suppressWarnings(as.complex(token))
            if (!is.na(z) || is.nan(z)) return(list(val = z, kind = "complex"))
        }
        list(val = v, kind = "character")
    }
    results <- lapply(x, convert_one)
    kinds <- vapply(results, function(r) r$kind, character(1L))
    priority <- c("character", "complex", "double", "integer", "logical")
    final <- "logical"
    for (k in kinds) {
        if (match(k, priority) < match(final, priority)) final <- k
    }
    # A logical token cannot be coerced alongside numeric tokens.
    if (final %in% c("integer", "double", "complex") && any(x %in% c("T", "TRUE", "F", "FALSE")))
        final <- "character"
    if (final == "character") {
        x[x %in% na.strings] <- NA_character_
        if (isTRUE(as.is)) return(x)
        return(factor(x))
    }
    if (loss_detected && numerals == "warn.loss") {
        warning("accuracy loss in conversion to numeric")
    }
    if (final == "complex") return(vapply(results, function(r) if (r$kind == "logical") NA_complex_ else as.complex(r$val), complex(1L)))
    if (final == "logical") return(vapply(results, function(r) if (r$kind == "logical") as.logical(r$val) else NA, logical(1L)))
    if (final == "integer") return(vapply(results, function(r) if (r$kind %in% c("logical", "integer")) as.integer(r$val) else NA_integer_, integer(1L)))
    vapply(results, function(r) if (r$kind %in% c("logical", "integer", "double")) as.numeric(r$val) else NA_real_, numeric(1L))
}
