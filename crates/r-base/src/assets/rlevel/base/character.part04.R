# GNU's strrep exactly as the element-wise repetition arranges: times
# recycled across the input, zero answering the empty string, negative
# values the invalid-times error.
strrep <- function(x, times) {
    if (any(times < 0)) stop("invalid 'times' value")
    n <- max(length(x), length(times))
    times <- rep_len(times, n)
    x <- rep_len(x, n)
    out <- vapply(seq_len(n), function(i) paste(rep(x[i], times[i]), collapse = ""), character(1))
    ## GNU's encoding propagation exactly — bytes-encoded input answers
    ## bytes-encoded output when the repetition keeps non-ASCII bytes.
    if (any(Encoding(x) == "bytes")) {
        marks <- character(n)
        for (i in seq_len(n)) {
            inenc <- Encoding(x[i])
            has_high <- any(as.numeric(charToRaw(out[i])) >= 128)
            marks[i] <- if (inenc == "bytes" && has_high) "bytes" else Encoding(out[i])
        }
        if (any(marks == "bytes")) Encoding(out) <- marks
    }
    out
}

## GNU character.c's strtol-backed lattice in pure R: leading ASCII
## whitespace and one sign are admitted, the whole remaining byte sequence
## must parse in the requested base, base zero applies C's decimal/octal/
## hexadecimal prefix rule, and trailing bytes or values outside R's signed
## integer range answer NA rather than an error.
.strtoi_digit <- function(byte) {
    if (byte >= 48 && byte <= 57) {
        byte - 48
    } else if (byte >= 65 && byte <= 90) {
        byte - 55
    } else if (byte >= 97 && byte <= 122) {
        byte - 87
    } else {
        -1
    }
}

.strtoi_one <- function(text, base) {
    if (is.na(text) || !nzchar(text)) return(NA_integer_)
    bytes <- as.integer(charToRaw(text))
    n <- length(bytes)
    pos <- 1L
    while (pos <= n && ((bytes[pos] >= 9 && bytes[pos] <= 13) || bytes[pos] == 32)) {
        pos <- pos + 1L
    }
    negative <- FALSE
    if (pos <= n && (bytes[pos] == 43 || bytes[pos] == 45)) {
        negative <- bytes[pos] == 45
        pos <- pos + 1L
    }
    if (pos > n) return(NA_integer_)

    actual_base <- base
    if (base == 0L) {
        if (bytes[pos] == 48) {
            actual_base <- 8L
            if (pos + 1L <= n && (bytes[pos + 1L] == 120 || bytes[pos + 1L] == 88)) {
                actual_base <- 16L
                pos <- pos + 2L
            }
        } else {
            actual_base <- 10L
        }
    } else if (base == 16L && pos + 1L <= n && bytes[pos] == 48 &&
               (bytes[pos + 1L] == 120 || bytes[pos + 1L] == 88)) {
        pos <- pos + 2L
    }

    seen <- FALSE
    magnitude <- 0
    overflow <- FALSE
    while (pos <= n) {
        digit <- .strtoi_digit(bytes[pos])
        if (digit < 0 || digit >= actual_base) break
        seen <- TRUE
        if (!overflow) {
            magnitude <- magnitude * actual_base + digit
            if (magnitude > 2147483648) overflow <- TRUE
        }
        pos <- pos + 1L
    }
    if (!seen || pos <= n || overflow) return(NA_integer_)
    limit <- if (negative) 2147483648 else 2147483647
    if (magnitude > limit) return(NA_integer_)
    as.integer(if (negative) -magnitude else magnitude)
}

strtoi <- function(x, base = 0L) {
    x <- as.character(x)
    base <- as.integer(base)
    if (length(base) < 1L || is.na(base[1L]) ||
        (base[1L] != 0L && (base[1L] < 2L || base[1L] > 36L))) {
        stop("invalid 'base' argument")
    }
    if (length(x) == 0L) return(integer(0))
    out <- integer(length(x))
    for (i in seq_along(x)) out[i] <- .strtoi_one(x[i], base[1L])
    out
}

