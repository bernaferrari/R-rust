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
    parts <- trimws(strsplit(line, "\\s+")[[1]])
    # scan()'s whitespace lattice ignores leading and repeated separators;
    # strsplit preserves the leading artifact as an empty field.
    parts <- parts[nzchar(parts)]
    # GNU's quote lattice exactly — delimited quotes strip from the field
    # exactly as the scan lattice arranges.
    nq <- nchar(parts)
    ends <- ifelse(nq >= 1, nq, 1L)
    quoted <- nq >= 2 & substr(parts, 1, 1) == '"' & substr(parts, ends, ends) == '"'
    inner_end <- ifelse(nq - 1 >= 2, nq - 1, 2L)
    if (any(quoted)) parts[quoted] <- substr(parts[quoted], 2, inner_end[quoted])
    parts
}

read.table <- function(file, header = FALSE, sep = "", dec = ".", na.strings = "NA",
                       colClasses = NA, stringsAsFactors = FALSE, row.names, text, ...) {
    # GNU's text arrangement exactly — the string input splits into lines
    # exactly as readLines on a textConnection arranges.
    lines <- if (!missing(text)) strsplit(text, "\n", fixed = TRUE)[[1]] else readLines(file)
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
        col_names <- first
        data_lines <- lines[-1]
    }
    rows <- lapply(data_lines, .read.table.splitline, sep = sep)
    nrows <- length(rows)
    columns <- vector("list", ncols)
    row_labels <- NULL
    if (row_name_offset == 1L) {
        row_labels <- vapply(rows, function(r) if (length(r) >= 1L) r[1] else "", character(1))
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

