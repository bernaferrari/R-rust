## GNU's strtrim exactly as the width-accumulation arrangement trims:
## characters append while the cumulative display width fits, zero-width
## combining forms never counting against the budget. Bytes-encoded
## elements hit the translation barrier exactly as the error arranges.
strtrim <- function(x, width) {
    ## GNU's coercion exactly — non-character input converts through the
    ## character channel before trimming, factors reading their labels.
    if (!is.character(x)) x <- as.character(x)
    ## GNU's width validation exactly — missing, negative, or
    ## non-conforming lengths are the invalid-width error, recycling
    ## never applying.
    if (any(is.na(width)) || any(width < 0)) stop("invalid 'width' argument")
    if (length(width) != 1L && length(width) != length(x)) stop("invalid 'width' argument")
    source_attrs <- attributes(x)
    n <- max(length(x), length(width))
    width <- rep_len(width, n)
    x <- rep_len(x, n)
    out <- character(n)
    for (i in seq_len(n)) {
        xi <- x[i]
        w <- width[i]
        if (Encoding(xi) == "bytes" && !is.na(xi)) {
            stop('translating strings with "bytes" encoding is not allowed')
        }
        if (is.na(xi) || is.na(w)) {
            out[i] <- NA_character_
            next
        }
        chars <- strsplit(xi, "", fixed = TRUE)[[1]]
        acc <- 0
        keep <- character(0)
        for (ch in chars) {
            cw <- nchar(ch, type = "width")
            ## GNU's control arrangement exactly — control characters
            ## occupy no display width in the trim accumulation.
            if (as.numeric(charToRaw(ch))[1] < 32) cw <- 0
            if (cw == 0) {
                keep <- c(keep, ch)
            } else if (acc + cw <= w) {
                acc <- acc + cw
                keep <- c(keep, ch)
            } else {
                break
            }
        }
        out[i] <- paste0(keep, collapse = "")
    }
    for (a in names(source_attrs)) {
        attr(out, a) <- source_attrs[[a]]
    }
    out
}

## GNU verbatim from src/library/base/R/strwrap.R — formatDL's table/list
## arrangements exactly as the pinned oracle, riding the primitive strwrap
## block-folding implementation above.
formatDL <-
function(x, y, style = c("table", "list"),
         width = 0.9 * getOption("width"), indent = NULL)
{
    if(is.list(x)) {
        if(length(x) == 2L && diff(lengths(x)) == 0L) {
            y <- x[[2L]]; x <- x[[1L]]
        }
        else
            stop("incorrect value for 'x'")
    }
    else if(is.matrix(x)) {
        if(NCOL(x) == 2L) {
            y <- x[, 2L]; x <- x[, 1L]
        }
        else
            stop("incorrect value for 'x'")
    }
    else if(missing(y) && !is.null(nms <- names(x))) {
        y <- x
        x <- nms
    }
    else if(length(x) != length(y))
        stop("'x' and 'y' must have the same length")
    x <- as.character(x)
    if(!length(x)) return(x)
    y <- as.character(y)

    style <- match.arg(style)

    if(is.null(indent))
        indent <- switch(style, table = width / 3, list = width / 9)
    ## change 2017-03-12 suggested by Bill Dunlap
    ## https://stat.ethz.ch/pipermail/r-devel/2017-March/073873.html
    ## if(indent > 0.5 * width)
    ##    warning("'indent' is too large for 'width' and will be reduced")
    indent <- min(indent, 0.5*width)

    indentString <- strrep(" ", indent)

    if(style == "table") {
        i <- (nchar(x, type="w") > indent - 3L)
        if(any(i))
            x[i] <- paste0(x[i], "\n", indentString)
        i <- !i
        if(any(i))
            x[i] <- formatC(x[i], width = indent, flag = "-")
        y <- lapply(strwrap(y, width = width - indent,
                            simplify = FALSE),
                    paste,
                    collapse = paste0("\n", indentString))
        r <- paste0(x, unlist(y))
    }
    else if(style == "list") {
        y <- strwrap(paste0(x, ": ", y), exdent = indent,
                     width = width, simplify = FALSE)
        r <- unlist(lapply(y, paste, collapse = "\n"))
    }
    r
}

