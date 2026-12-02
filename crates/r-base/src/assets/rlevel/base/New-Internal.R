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

## GNU verbatim from src/library/base/R/New-Internal.R — thin .Internal
## wrappers whose closures carry GNU's exact argument matching.
atan2 <- function(y, x) .Internal(atan2(y, x))

## src/library/base/R/backquote.R
enquote <- function(cl) as.call(list(quote(base::quote), cl))

do.call <- function(what, args, quote = FALSE, envir = parent.frame())
{
    if (!is.list(args))
	stop("second argument must be a list")
    if (quote)
	args <- lapply(args, enquote)
    .Internal(do.call(what, args, envir))
}

format.info <- function(x, digits = NULL, nsmall = 0L)
    .Internal(format.info(x, digits, nsmall))

gc <- function(verbose = getOption("verbose"),	reset=FALSE, full=TRUE)
{
    res <- .Internal(gc(verbose, reset, full))
    res <- matrix(res, 2L, 7L,
		  dimnames = list(c("Ncells","Vcells"),
		  c("used", "(Mb)", "gc trigger", "(Mb)",
		    "limit (Mb)", "max used", "(Mb)")))
    if(all(is.na(res[, 5L]))) res[, -5L] else res
}


lengths <- function(x, use.names=TRUE) .Internal(lengths(x, use.names))

assign <-
    function (x, value, pos = -1, envir = as.environment(pos),
              inherits = FALSE, immediate = TRUE)
    .Internal(assign(x, value, envir, inherits))

## do_list2env in ../../../main/envir.c
list2env <- function(x, envir = NULL, parent = parent.frame(),
		     hash = (length(x) > 100), size = max(29L, length(x)))
{
    if (is.null(envir)) envir <- new.env(hash=hash, parent=parent, size=size)
    .Internal(list2env(x, envir))
}

## GNU verbatim from src/library/base/R/unlist.R — the closure owns the
## recursive-control validation and the factor-collapsing lattice.
unlist <- function(x, recursive=TRUE, use.names=TRUE)
{
    ## for better error messages (islistfactor is not viisble)
    if(is.function(recursive) || length(recursive) != 1L)
        stop("'recursive' must be a length-1 vector")
    if(is.na(recursive)) stop("'recursive' is NA")
    if(.Internal(islistfactor(x, recursive))) {
        URapply <-
            if(recursive) # use rapply()
                 function(x, Fn) .Internal(unlist(rapply(x, Fn, how="list"), recursive, FALSE))
            else function(x, Fn) .Internal(unlist(lapply(x, Fn),             recursive, FALSE))
        lv <- unique(URapply(x, levels))
        nm <- if(use.names) names(.Internal(unlist(x, recursive, use.names)))
        res <- match(URapply(x, as.character), lv)
        ## we cannot make this ordered as level set may have been changed
        structure(res, levels=lv, names=nm, class="factor")
    } else .Internal(unlist(x, recursive, use.names))
}

## GNU verbatim from src/library/base/R/New-Internal.R.
nchar <- function(x, type = "chars", allowNA = FALSE, keepNA = NA)
    .Internal(nchar(x, type, allowNA, keepNA))

## GNU verbatim from src/library/base/R/New-Internal.R.
sprintf <- function(fmt, ...) .Internal(sprintf(fmt, ...))

## GNU verbatim from src/library/base/R/paste.R.
paste <- function (..., sep = " ", collapse = NULL, recycle0=FALSE)
    .Internal(paste(list(...), sep, collapse, recycle0))
paste0 <- function(..., collapse = NULL, recycle0=FALSE)
    .Internal(paste0(list(...), collapse, recycle0))

## GNU verbatim from src/library/base/R/connections.R — the standard
## terminal constructors and connection closures carrying GNU's exact
## argument matching around the internal entries.
stdin <- function() .Internal(stdin())
stdout <- function() .Internal(stdout())
stderr <- function() .Internal(stderr())

readLines <- function(con = stdin(), n = -1L, ok = TRUE, warn = TRUE,
                      encoding = "unknown", skipNul = FALSE)
{
    if(is.character(con)) {
        con <- file(con, "r")
        on.exit(close(con))
    }
    .Internal(readLines(con, n, ok, warn, encoding, skipNul))
}

writeLines <- function(text, con = stdout(), sep = "\n", useBytes = FALSE)
{
    if(!is.character(text))
        stop("can only write character objects")
    if(is.character(con)) {
        con <- file(con, "w")
        on.exit(close(con))
    }
    .Internal(writeLines(text, con, sep, useBytes))
}

isOpen <- function(con, rw = "")
{
    rw <- pmatch(rw, c("read", "write"), 0L)
    .Internal(isOpen(con, rw))
}

close <- function(con, ...)
    UseMethod("close")

close.connection <- function (con, type = "rw", ...)
    .Internal(close(con, type))

file <- function(description = "", open = "", blocking = TRUE,
                 encoding = getOption("encoding"), raw = FALSE,
                 method = getOption("url.method", "default")) {
    .Internal(file(description, open, blocking, encoding, method, raw))
}
pipe <- function(description, open = "", encoding = getOption("encoding"))
    .Internal(pipe(description, open, encoding))

## GNU verbatim from src/library/base/R/cat.R.
cat <- function(..., file = "", sep = " ", fill = FALSE,
                labels = NULL, append = FALSE)
{
    if(is.character(file))
        if(file == "") file <- stdout()
        else if(startsWith(file, "|")) {
            file <- pipe(substring(file, 2L), "w")
            on.exit(close(file))
        } else {
            file <- file(file, ifelse(append, "a", "w"))
            on.exit(close(file))
        }
    .Internal(cat(list(...), file, sep, fill, labels, append))
}

## GNU base/R/connections.R
isSeekable <- function(con)
    .Internal(isSeekable(con))

seek <- function(con, ...)
    UseMethod("seek")

seek.connection <- function(con, where = NA, origin = "start", rw = "", ...)
{
    origin <- pmatch(origin, c("start", "current", "end"))
    rw <- pmatch(rw, c("read", "write"), 0L)
    if(is.na(origin))
        stop("'origin' must be one of 'start', 'current' or 'end'")
    .Internal(seek(con, as.double(where), origin, rw))
}

summary.connection <- function(object, ...)
    .Internal(summary.connection(object))

readBin <- function(con, what, n = 1L, size = NA_integer_, signed = TRUE,
                    endian = .Platform$endian)
{
    if (!endian %in% c("big", "little", "swap"))
        stop("invalid 'endian' argument")
    if(is.character(con)) {
        con <- file(con, "rb")
        on.exit(close(con))
    }
    swap <- endian != .Platform$endian
    if(!is.character(what) || is.na(what) ||
       length(what) != 1L || ## hence length(what) == 1:
       !any(what == c("numeric", "double", "integer", "int", "logical",
	    "complex", "character", "raw")))
	what <- typeof(what)
    .Internal(readBin(con, what, n, size, signed, swap))
}

writeBin <-
    function(object, con, size = NA_integer_, endian = .Platform$endian,
             useBytes = FALSE)
{
    if (!endian %in% c("big", "little", "swap"))
        stop("invalid 'endian' argument")
    swap <- endian != .Platform$endian
    if(!is.vector(object) || mode(object) == "list")
        stop("can only write vector objects")
    if(is.character(con)) {
        con <- file(con, "wb")
        on.exit(close(con))
    }
    .Internal(writeBin(object, con, size, swap, useBytes))
}

alist <- function(...) as.list(sys.call())[-1L]

textConnection <- function(object, open = "r", local = FALSE,
                           name = deparse1(substitute(object)),
                           encoding = c("", "bytes", "UTF-8"))
{
    env <- if (local) parent.frame() else .GlobalEnv
    type <- match(match.arg(encoding), c("", "bytes", "UTF-8"))
    if(!(is.character(name) && length(name) == 1))
        stop(gettextf("'%s' must be a character string", "name"), domain = NA)
    .Internal(textConnection(name, object, open, env, type))
}

textConnectionValue <- function(con) .Internal(textConnectionValue(con))

prmatrix <-
    function (x, rowlab = dn[[1]], collab = dn[[2]],
              quote = TRUE, right = FALSE,
              na.print = NULL, ...)
{
    x <- as.matrix(x)
    dn <- dimnames(x)
    .Internal(prmatrix(x, rowlab, collab, quote, right, na.print))
}

array <-
function(data = NA, dim = length(data), dimnames = NULL)
{
    ## allow for as.vector.factor (converts to character)
    if(is.atomic(data) && !is.object(data))
        return(.Internal(array(data, dim, dimnames)))
    data <- as.vector(data)
    ## package rv has an as.vector() method which leave this as a classed list
    if(is.object(data)) {
        dim <- as.integer(dim)
        if (!length(dim)) stop("'dim' cannot be of length 0")
        vl <- prod(dim)
        if(length(data) != vl) {
            ## C code allows long vectors, but rep() does not.
            if(vl > .Machine$integer.max)
                stop("'dim' specifies too large an array")
            data <- rep_len(data, vl)
        }
        if(length(dim)) dim(data) <- dim
        if(is.list(dimnames) && length(dimnames)) dimnames(data) <- dimnames
        data
    } else .Internal(array(data, dim, dimnames))
}

deparse1 <- function(expr, collapse = " ", width.cutoff = 500L, ...)
    paste(deparse(expr, width.cutoff, ...), collapse = collapse)
