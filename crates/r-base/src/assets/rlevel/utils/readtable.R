# GNU's read.table lattice exactly — the delimited arrangement with the
# type-inference lattice exactly as utils arranges: columns infer integer
# then double then character, na.strings receding to missing exactly as
# the scan lattice arranges.
.read.table.splitline <- function(line, sep) {
    if (sep != "") {
        # GNU's field lattice exactly — quoted fields carry the separator
        # verbatim exactly as the scan lattice arranges, the quotes
        # themselves stripping from the value.
        chars <- strsplit(line, "", fixed = TRUE)[[1]]
        fields <- character()
        current <- ""
        in_quotes <- FALSE
        was_quoted <- FALSE
        for (ch in chars) {
            if (ch == '"') {
                in_quotes <- !in_quotes
                was_quoted <- TRUE
            } else if (ch == sep && !in_quotes) {
                fields <- c(fields, current)
                current <- ""
                was_quoted <- FALSE
            } else {
                current <- paste0(current, ch)
            }
        }
        fields <- c(fields, current)
        return(fields)
    }
    # GNU scan's whitespace lattice is quote-aware only at field starts:
    # whitespace inside a quoted field is data, an apostrophe inside an
    # ordinary word is literal, and a closing quote terminates its field
    # immediately even when ordinary text follows without whitespace.
    chars <- strsplit(line, "", fixed = TRUE)[[1]]
    fields <- character()
    current <- ""
    quote <- ""
    active <- FALSE
    field_start <- TRUE
    i <- 1L
    while (i <= length(chars)) {
        ch <- chars[[i]]
        if (nzchar(quote)) {
            if (ch == "\\" && i < length(chars) && chars[[i + 1L]] == quote) {
                current <- paste0(current, quote)
                i <- i + 2L
                next
            }
            if (ch == quote) {
                quote <- ""
                fields <- c(fields, current)
                current <- ""
                active <- FALSE
                field_start <- TRUE
            } else {
                current <- paste0(current, ch)
            }
        } else if (grepl("[[:space:]]", ch)) {
            if (active) {
                fields <- c(fields, current)
                current <- ""
                active <- FALSE
            }
            field_start <- TRUE
        } else if (field_start && ch %in% c('"', "'")) {
            quote <- ch
            active <- TRUE
            field_start <- FALSE
        } else {
            current <- paste0(current, ch)
            active <- TRUE
            field_start <- FALSE
        }
        i <- i + 1L
    }
    if (active) fields <- c(fields, current)
    fields
}

# scan logical records rather than physical lines: an unclosed quote admits
# embedded newlines into the same field exactly as GNU's scan lattice arranges.
# Quote recognition uses the same field-start rule as tokenization so literal
# apostrophes inside words do not accidentally join unrelated records.
.read.table.logical_lines <- function(lines) {
    out <- character()
    pending <- ""
    quote <- ""
    field_start <- TRUE
    for (line in lines) {
        line <- if (nzchar(pending) || nzchar(quote)) paste0(pending, "\n", line) else line
        chars <- strsplit(line, "", fixed = TRUE)[[1]]
        i <- 1L
        while (i <= length(chars)) {
            ch <- chars[[i]]
            if (nzchar(quote)) {
                if (ch == "\\" && i < length(chars) && chars[[i + 1L]] == quote) {
                    i <- i + 2L
                    next
                }
                if (ch == quote) {
                    quote <- ""
                    field_start <- TRUE
                }
            } else if (grepl("[[:space:]]", ch)) {
                field_start <- TRUE
            } else if (field_start && ch %in% c('"', "'")) {
                quote <- ch
                field_start <- FALSE
            } else {
                field_start <- FALSE
            }
            i <- i + 1L
        }
        if (nzchar(quote)) {
            pending <- line
        } else {
            out <- c(out, line)
            pending <- ""
            field_start <- TRUE
        }
    }
    if (nzchar(pending) || nzchar(quote)) out <- c(out, pending)
    out
}

read.table <- function(file, header = FALSE, sep = "", dec = ".", na.strings = "NA",
                       colClasses = NA, stringsAsFactors = FALSE, row.names, text, ...) {
    # GNU's text arrangement exactly — the string input splits into lines
    # exactly as readLines on a textConnection arranges.
    lines <- if (!missing(text)) strsplit(text, "\n", fixed = TRUE)[[1]] else readLines(file)
    lines <- .read.table.logical_lines(lines)
    lines <- lines[nzchar(lines)]
    if (length(lines) == 0) stop("no lines available in input")
    first <- .read.table.splitline(lines[1], sep)
    ncols <- length(first)
    col_names <- NULL
    data_lines <- lines
    row_name_offset <- 0L
    # GNU's missing-header inference exactly: when the first line carries
    # one fewer field than the second, it is a header and its missing first
    # field is the row-name column. This is the shape of the installed
    # datasets/*.tab files such as morley.tab.
    if (!header && length(lines) >= 2L) {
        second <- .read.table.splitline(lines[2], sep)
        if (length(first) == length(second) - 1L) {
            header <- TRUE
            row_name_offset <- 1L
            ncols <- length(second) - 1L
        }
    }
    if (header) {
        col_names <- make.names(first, unique = TRUE)
        data_lines <- lines[-1]
    }
    rows <- lapply(data_lines, .read.table.splitline, sep = sep)
    nrows <- length(rows)
    columns <- vector("list", ncols)
    row_labels <- NULL
    if (row_name_offset == 1L) {
        row_labels <- vapply(rows, function(r) if (length(r) >= 1L) r[1] else "", character(1))
    }
    if (!is.null(names(colClasses))) {
        cc <- rep(NA_character_, ncols)
        m <- match(names(colClasses), col_names)
        ok <- !is.na(m)
        # GNU's warning lattice exactly as utils' readtable arranges —
        # any named class without a column answers the warning once.
        if (any(!ok))
            warning("not all columns named in 'colClasses' exist")
        cc[m[ok]] <- colClasses[ok]
        colClasses <- cc
    } else if (length(colClasses) > 0L) {
        colClasses <- rep_len(colClasses, ncols)
    }
    for (j in seq_len(ncols)) {
        raw <- vapply(rows, function(r) {
            k <- j + row_name_offset
            if (length(r) >= k) r[k] else ""
        }, character(1))
        missing_mask <- raw %in% na.strings | !nzchar(raw)
        # GNU's colClasses lattice exactly — the declared class coerces
        # directly, inference receding exactly as utils arranges.
        declared <- if (length(colClasses) >= j && !is.na(colClasses[j])) colClasses[j] else NA
        if (!is.na(declared)) {
            col <- switch(declared,
                integer = { v <- rep(NA_integer_, nrows); v[!missing_mask] <- as.integer(raw[!missing_mask]); v },
                numeric = { v <- rep(NA_real_, nrows); v[!missing_mask] <- as.numeric(raw[!missing_mask]); v },
                double = { v <- rep(NA_real_, nrows); v[!missing_mask] <- as.numeric(raw[!missing_mask]); v },
                logical = { v <- rep(NA, nrows); v[!missing_mask] <- as.logical(raw[!missing_mask]); v },
                character = { v <- raw; v[missing_mask] <- NA_character_; v },
                factor = { v <- raw; v[missing_mask] <- NA_character_; factor(v) },
                raw)
            columns[[j]] <- col
            next
        }
        # Try logical columns before numeric and character columns.
        present <- raw[!missing_mask]
        if (all(present %in% c("T", "F", "TRUE", "FALSE"))) {
            col <- rep(NA, nrows)
            col[!missing_mask] <- present %in% c("T", "TRUE")
            columns[[j]] <- col
            next
        }
        ints <- suppressWarnings(as.integer(raw[!missing_mask]))
        numd <- suppressWarnings(as.numeric(raw[!missing_mask]))
        is_int <- all(!is.na(ints)) && all(grepl("^[-+]?[0-9]+$", raw[!missing_mask]))
        is_num <- all(!is.na(numd))
        if (is_int && any(!missing_mask)) {
            col <- rep(NA_integer_, nrows)
            col[!missing_mask] <- as.integer(raw[!missing_mask])
        } else if (is_num && any(!missing_mask)) {
            col <- rep(NA_real_, nrows)
            col[!missing_mask] <- as.numeric(raw[!missing_mask])
        } else {
            col <- raw
            col[missing_mask] <- NA_character_
        }
        columns[[j]] <- col
    }
    if (is.null(col_names)) col_names <- paste0("V", seq_len(ncols))
    df <- as.data.frame(columns, col.names = col_names, stringsAsFactors = stringsAsFactors)
    names(df) <- col_names
    # GNU data frames carry automatic row names in compact c(NA, -n)
    # form. Round-tripping through write.csv/read.csv preserves object
    # identity only if the reader uses that canonical representation too.
    if (is.null(row_labels)) {
        row.names(df) <- NULL
    } else {
        row.names(df) <- row_labels
    }
    df
}

read.csv <- function(file, header = TRUE, sep = ",", ...) {
    read.table(file, header = header, sep = sep, ...)
}

read.csv2 <- function(file, header = TRUE, sep = ";", dec = ",", ...) {
    read.table(file, header = header, sep = sep, dec = dec, ...)
}

read.delim <- function(file, header = TRUE, sep = "\t", ...) {
    read.table(file, header = header, sep = sep, ...)
}

