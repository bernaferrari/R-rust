# Adapted from GNU R src/library/utils/R/readtable.R, R Core Team (GPL-2.0-or-later).
read.table <- function (file, header = FALSE, sep = "", quote = "\"'", dec = ".",
    numerals = c("allow.loss", "warn.loss", "no.loss"), row.names,
    col.names, as.is = !stringsAsFactors, tryLogical = TRUE,
    na.strings = "NA", colClasses = NA, nrows = -1, skip = 0,
    check.names = TRUE, fill = !blank.lines.skip, strip.white = FALSE,
    blank.lines.skip = TRUE, comment.char = "#", allowEscapes = FALSE,
    flush = FALSE, stringsAsFactors = FALSE, fileEncoding = "",
    encoding = "unknown", text, skipNul = FALSE)
{
    from.text <- missing(file) && !missing(text)
    if (from.text) {
        file <- textConnection(text, encoding = "UTF-8")
        encoding <- "UTF-8"
        on.exit(close(file))
    }
    if (is.character(file)) {
        file <- file(file, "rt", encoding = fileEncoding)
        on.exit(close(file))
    }
    if (!inherits(file, "connection"))
        stop("'file' must be a character string or connection")
    if (!isOpen(file, "rt")) {
        open(file, "rt")
        on.exit(close(file))
    }
    numerals <- if (missing(numerals)) "allow.loss" else match.arg(numerals)
    if (skip > 0L) readLines(file, skip)
    nprobe <- if (nrows < 0L) 5L else min(5L, header + nrows)
    lines <- .External(C_readtablehead, file, nprobe, comment.char,
                       blank.lines.skip, quote, sep, skipNul)
    if (encoding %in% c("UTF-8", "latin1"))
        Encoding(lines) <- encoding
    nlines <- length(lines)
    if (!nlines) {
        if (missing(col.names)) stop("no lines available in input")
        rlabp <- FALSE
        cols <- length(col.names)
    } else {
        if (nlines > 1L && length(strip.white) != 1L)
            stop("invalid 'strip.white' length")
        # Probe field counts with scan() just as GNU R's read.table does
        # (PR#7789): count.fields() does not handle escaped quotes in
        # whitespace-separated mode, whereas scan() matches the body parser.
        # Without quotes, escapes, comments or blank lines, only separators
        # determine the width. Append a sentinel to count trailing empty fields.
        plain.csv <- identical(sep, ",") && identical(quote, '"') &&
            identical(comment.char, "") && identical(allowEscapes, FALSE) &&
            identical(strip.white, FALSE) && identical(encoding, "UTF-8") &&
            all(nzchar(lines)) && !any(grepl('"', lines, fixed = TRUE))
        if (plain.csv) {
            counts <- lengths(strsplit(paste0(lines, "."), ",", fixed = TRUE))
        } else {
            counts <- integer(nlines)
            for (i in seq_len(nlines)) {
                counts[i] <- length(scan(text = lines[i], what = "", sep = sep,
                    quote = quote, nlines = 1L, quiet = TRUE, skip = 0L,
                    strip.white = if (i == 1L) TRUE else strip.white,
                    blank.lines.skip = FALSE,
                    na.strings = if (i == 1L) character() else na.strings,
                    comment.char = comment.char, allowEscapes = allowEscapes,
                    encoding = encoding, skipNul = skipNul))
            }
        }
        records <- which(counts > 0L | !blank.lines.skip)
        if (!length(records)) {
            if (missing(col.names)) stop("no lines available in input")
            rlabp <- FALSE
            cols <- length(col.names)
        } else {
            widths <- if (plain.csv) counts else counts[head(records, nprobe)]
            col1 <- if (missing(col.names)) widths[1L] else length(col.names)
            cols <- max(col1, widths[-1L])
            rlabp <- (cols - col1) == 1L
            if (rlabp && missing(header)) header <- TRUE
            if (!header) rlabp <- FALSE
            if (header) {
                start <- seq_len(records[1L])
                # Reuse simple headers when scan would have no quoting,
                # whitespace, encoding or trailing empty fields to process.
                first <- if (plain.csv && !endsWith(lines[1L], ",") &&
                             !grepl("[^A-Za-z0-9_,.]", lines[1L]))
                    strsplit(lines[1L], ",", fixed = TRUE)[[1L]]
                else scan(text = lines[start], what = "", sep = sep, quote = quote,
                    quiet = TRUE, strip.white = TRUE, na.strings = character(),
                    comment.char = comment.char, allowEscapes = allowEscapes,
                    encoding = encoding, skipNul = skipNul)
                lines <- lines[-start]
                if (missing(col.names)) col.names <- first
                else if (length(first) != length(col.names))
                    warning("header and 'col.names' are of different lengths")
            } else if (missing(col.names)) col.names <- paste0("V", seq_len(cols))
            if (length(col.names) + rlabp < cols) stop("more columns than column names")
            if (cols == 0L) stop("first five rows are empty: giving up")
        }
    }
    if (check.names)
        col.names <- make.names(col.names, unique = TRUE)
    if (rlabp)
        col.names <- c("row.names", col.names)
    ## Only an in-memory source can be retried without moving an external
    ## connection. Keep header inference, name repair and row names in R.
    data <- NULL
    if (from.text && nlines && plain.csv && !rlabp && missing(colClasses) &&
        missing(na.strings) && missing(nrows) && missing(skip) && identical(dec, "."))
        data <- .Internal(rportDecimalRecords(text, col.names, header))
    if (missing(colClasses)) {
        colClasses <- rep_len(NA, cols)
        what <- rep.int(list(""), cols)
        names(what) <- col.names
        known <- rep_len(FALSE, cols)
        keep <- rep_len(TRUE, cols)
    } else {
        nmColClasses <- names(colClasses)
        if (is.null(nmColClasses)) {
            if (length(colClasses) < cols)
                colClasses <- rep_len(colClasses, cols)
        }
        else {
            tmp <- rep_len(NA_character_, cols)
            names(tmp) <- col.names
            i <- match(nmColClasses, col.names, 0L)
            if (any(i <= 0L))
                warning("not all columns named in 'colClasses' exist")
            tmp[i[i > 0L]] <- colClasses[i > 0L]
            colClasses <- tmp
        }
        what <- rep.int(list(""), cols)
        names(what) <- col.names
        colClasses[colClasses %in% c("real", "double")] <- "numeric"
        known <- colClasses %in% c("logical", "integer", "numeric",
            "complex", "character", "raw")
        what[known] <- lapply(colClasses[known], do.call, list(0))
        what[colClasses %in% "NULL"] <- list(NULL)
        keep <- !vapply(what, is.null, NA)
    }
    if (is.null(data)) {
        if (length(lines)) pushBack(lines, file)
        data <- scan(file = file, what = what, sep = sep, quote = quote,
            dec = dec, nmax = nrows, skip = 0, na.strings = na.strings,
            quiet = TRUE, fill = fill, strip.white = strip.white,
            blank.lines.skip = blank.lines.skip, multi.line = FALSE,
            comment.char = comment.char, allowEscapes = allowEscapes,
            flush = flush, encoding = encoding, skipNul = skipNul)
    } else known <- keep
    nlines <- length(data[[which.max(keep)]])
    if (cols != length(data)) {
        warning("cols = ", cols, " != length(data) = ", length(data),
            domain = NA)
        cols <- length(data)
    }
    if (is.logical(as.is)) {
        as.is <- rep_len(as.is, cols)
    }
    else if (is.numeric(as.is)) {
        if (any(as.is < 1 | as.is > cols))
            stop("invalid numeric 'as.is' expression")
        i <- rep.int(FALSE, cols)
        i[as.is] <- TRUE
        as.is <- i
    }
    else if (is.character(as.is)) {
        i <- match(as.is, col.names, 0L)
        if (any(i <= 0L))
            warning("not all columns named in 'as.is' exist")
        i <- i[i > 0L]
        as.is <- rep.int(FALSE, cols)
        as.is[i] <- TRUE
    }
    else if (length(as.is) != cols)
        stop(gettextf("'as.is' has the wrong length %d  != cols = %d",
            length(as.is), cols), domain = NA)
    do <- keep & !known
    if (rlabp)
        do[1L] <- FALSE
    for (i in (1L:cols)[do]) {
        data[[i]] <- if (is.na(colClasses[i]))
            type.convert(data[[i]], as.is = as.is[i], dec = dec,
                numerals = numerals, na.strings = character(0L),
                tryLogical = tryLogical)
        else if (colClasses[i] == "factor")
            as.factor(data[[i]])
        else if (colClasses[i] == "Date")
            as.Date(data[[i]])
        else if (colClasses[i] == "POSIXct")
            as.POSIXct(data[[i]])
        else methods::as(data[[i]], colClasses[i])
    }
    compactRN <- TRUE
    if (missing(row.names)) {
        if (rlabp) {
            row.names <- data[[1L]]
            data <- data[-1L]
            keep <- keep[-1L]
            compactRN <- FALSE
        }
        else row.names <- .set_row_names(as.integer(nlines))
    }
    else if (is.null(row.names)) {
        row.names <- .set_row_names(as.integer(nlines))
    }
    else if (is.character(row.names)) {
        compactRN <- FALSE
        if (length(row.names) == 1L) {
            rowvar <- (1L:cols)[match(col.names, row.names, 0L) ==
                1L]
            row.names <- data[[rowvar]]
            data <- data[-rowvar]
            keep <- keep[-rowvar]
        }
    }
    else if (is.numeric(row.names) && length(row.names) == 1L) {
        compactRN <- FALSE
        rlabp <- row.names
        row.names <- data[[rlabp]]
        data <- data[-rlabp]
        keep <- keep[-rlabp]
    }
    else stop("invalid 'row.names' specification")
    data <- data[keep]
    if (is.object(row.names) || !(is.integer(row.names)))
        row.names <- as.character(row.names)
    if (!compactRN) {
        if (length(row.names) != nlines)
            stop("invalid 'row.names' length")
        if (anyDuplicated(row.names))
            stop("duplicate 'row.names' are not allowed")
        if (anyNA(row.names))
            stop("missing values in 'row.names' are not allowed")
    }
    class(data) <- "data.frame"
    attr(data, "row.names") <- row.names
    data
}
