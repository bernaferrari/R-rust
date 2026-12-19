factorial <- function(x) gamma(x + 1)
lfactorial <- function(x) lgamma(x + 1)

encodeString <- function(x, width = 0, quote = "", na.encode = TRUE,
                         justify = c("left", "right", "centre", "none")) {
    justify <- match.arg(justify)
    nms <- names(x)
    x <- as.character(x)
    if (length(quote) != 1L) stop("invalid 'quote' value")
    if (is.na(quote)) quote <- "N"
    if (nchar(quote, type = "bytes") > 1L)
        warning("only the first character of 'quote' will be used")
    if (length(width) != 1L || (!is.na(width) && width < 0))
        stop("invalid 'width' value")

    fields <- .Internal(rportEncodeStringFields(x, quote))
    out <- fields[[1L]]
    sizes <- fields[[2L]]
    present <- if (na.encode) rep(TRUE, length(x)) else !is.na(x)
    out[!present] <- NA_character_
    if (is.na(width)) width <- max(c(0L, fields[[3L]][present]))
    if (justify != "none" && width > 0L) {
        for (i in which(present & sizes < width)) {
            pad <- width - sizes[i]
            left <- switch(justify, right = pad, centre = pad %/% 2L, 0L)
            out[i] <- paste0(strrep(" ", left), out[i], strrep(" ", pad - left))
        }
    }
    if (!is.null(nms)) names(out) <- nms
    out
}

## GNU verbatim from src/library/base/R/New-Internal.R — thin .Internal
## wrappers whose closures carry GNU's exact argument matching.
commandArgs <- function(trailingOnly = FALSE) {
    args <- .Internal(commandArgs())
    if(trailingOnly) {
        m <- match("--args", args, 0L)
        if(m) args[-seq_len(m)] else character()
    } else args
}

atan2 <- function(y, x) .Internal(atan2(y, x))
Cstack_info <- function() .Internal(Cstack_info())

.row <- function(dim) {
    d <- as.integer(dim)
    if (length(d) != 2L || any(is.na(d)) || any(d < 0L))
        stop("a matrix-like object is required as argument to 'row'")
    matrix(rep(seq_len(d[1L]), times = d[2L]), nrow = d[1L], ncol = d[2L])
}

.col <- function(dim) {
    d <- as.integer(dim)
    if (length(d) != 2L || any(is.na(d)) || any(d < 0L))
        stop("a matrix-like object is required as argument to 'col'")
    matrix(rep(seq_len(d[2L]), each = d[1L]), nrow = d[1L], ncol = d[2L])
}

.NotYetUsed <- function(arg, error = TRUE) {
    msg <- gettextf("argument '%s' is not used (yet)", arg)
    if (error) stop(msg, domain = NA, call. = FALSE)
    else warning(msg, domain = NA, call. = FALSE)
}

.NotYetImplemented <- function()
    stop(gettextf("'%s' is not implemented yet", as.character(sys.call(sys.parent()))[1L]),
         call. = FALSE, domain = NA)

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

open <- function(con, ...)
    UseMethod("open")

open.connection <- function(con, open = "r", blocking = TRUE, ...)
    invisible(.Internal(open(con, open, blocking)))

pushBack <- function(data, connection, newLine = TRUE,
                     encoding = c("", "bytes", "UTF-8"))
    invisible(.Internal(pushBack(data, connection, newLine, match.arg(encoding))))

clearPushBack <- function(connection)
    invisible(.Internal(clearPushBack(connection)))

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

## GNU base/R/connections.R compressed-file constructors.
gzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 6)
    .Internal(gzfile(description, open, encoding, compression))
bzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 9)
    .Internal(bzfile(description, open, encoding, compression))
xzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 6)
    .Internal(xzfile(description, open, encoding, compression))
unz <- function(description, filename, open = "",
                encoding = getOption("encoding"))
    .Internal(unz(paste(description, filename, sep = ":"), open, encoding))

.OBJSXP <- function() .Internal(rportObjSxp())

.enc2utf8_sub <- function(x) {
    if (!is.character(x) || !length(x)) return(x)
    out <- enc2utf8(x)
    bad <- !is.na(out) & !validUTF8(out)
    if (any(bad)) {
        out[bad] <- iconv(out[bad], from = "UTF-8", to = "UTF-8", sub = "byte")
    }
    out
}

## GNU verbatim from src/library/base/R/connections.R — character input is
## collapsed with newlines before compression; the internal entries receive
## GNU's positional codec integers exactly as match() arranges.
memCompress <-
    function(from, type = c("gzip", "bzip2", "xz", "zstd", "none"))
{
    if(is.character(from))
        from <- charToRaw(paste(from, collapse = "\n"))
    else if(!is.raw(from)) stop("'from' must be raw or character")
    type <- match(match.arg(type), c("none", "gzip", "bzip2", "xz", "zstd"))
    .Internal(memCompress(from, type))
}

memDecompress <-
    function(from,
             type = c("unknown", "gzip", "bzip2", "xz", "zstd", "none"),
             asChar = FALSE)
{
    type <- match(match.arg(type),
                  c("none", "gzip", "bzip2", "xz", "unknown", "zstd"))
    ans <- .Internal(memDecompress(from, type))
    if(asChar) rawToChar(ans) else ans
}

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

## GNU connections.R's introspection surface exactly.
getAllConnections <- function() .Internal(getAllConnections())

showConnections <- function(all = FALSE)
{
    gc() # to run finalizers
    set <- getAllConnections()
    if(!all) set <- set[set > 2L]
    ans <- matrix("", length(set), 7L)
    for(i in seq_along(set)) ans[i, ] <- unlist(summary.connection(set[i]))
    rownames(ans) <- set
    colnames(ans) <- c("description", "class", "mode", "text", "isopen",
                       "can read", "can write")
    if(!all) ans[ans[, 5L] == "opened", , drop = FALSE]
    else ans[, , drop = FALSE]
}

closeAllConnections <- function()
{
    if(sink.number() > 0L)
        for(i in seq_len(sink.number())) sink()
    sink(type = "message")
    gc() # to run finalizers
    set <- getAllConnections()
    set <- set[set > 2L]
    for(i in seq_along(set)) close(getConnection(set[i]))
    invisible()
}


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

readChar <- function(con, nchars, useBytes = FALSE)
{
    if(is.character(con)) {
        con <- file(con, "rb")
        on.exit(close(con))
    }
    .Internal(readChar(con, as.integer(nchars), useBytes))
}

writeChar <- function(object, con, nchars = nchar(object, type="chars"),
                      eos = "", useBytes = FALSE)
{
    if(!is.character(object))
        stop("can only write character objects")
    if(is.character(con)) {
        con <- file(con, "wb")
        on.exit(close(con))
    }
    .Internal(writeChar(object, con, as.integer(nchars), eos, useBytes))
}

gzcon <- function(con, level = 6, allowNonCompressed = TRUE, text = FALSE)
    .Internal(gzcon(con, level, allowNonCompressed, text))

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

## GNU verbatim from src/library/base/R/New-Internal.R.
args <- function(name) .Internal(args(name))

env.profile <- function(env) .Internal(env.profile(env))

debug <- function(fun, text = "", condition = NULL, signature = NULL) {
    if (is.null(signature))
        .Internal(debug(fun, text, condition))
    else if (requireNamespace("methods"))
        methods:::.debugMethod(fun, text, condition, signature, once = FALSE)
    else stop("failed to load the methods package for debugging by signature")
}

debugonce <- function(fun, text = "", condition = NULL, signature = NULL) {
    if (is.null(signature))
        .Internal(debugonce(fun, text, condition))
    else if (requireNamespace("methods"))
        methods:::.debugMethod(fun, text, condition, signature, once = TRUE)
    else stop("failed to load the methods package for debugging by signature")
}

undebug <- function(fun, signature = NULL) {
    if (is.null(signature))
        .Internal(undebug(fun))
    else if (requireNamespace("methods"))
        methods:::.undebugMethod(fun, signature = signature)
    else stop("failed to load methods package for undebugging by signature")
}

isdebugged <- function(fun, signature = NULL) {
    if (is.null(signature))
        .Internal(isdebugged(fun))
    else if (requireNamespace("methods"))
        methods:::.isMethodDebugged(fun, signature)
    else stop("failed to load methods package for handling signature")
}

Sys.sleep <- function(time) .Internal(Sys.sleep(time))

Sys.glob <- function(paths, dirmark = FALSE) .Internal(Sys.glob(path.expand(paths), dirmark))

readRenviron <- function(path) .Internal(readRenviron(path))

readline <- function(prompt = "") .Internal(readline(prompt))

isatty <- function(con) {
    if (!inherits(con, "terminal"))
        FALSE
    else .Internal(isatty(con))
}

isIncomplete <- function(con) .Internal(isIncomplete(con))

flush.connection <- function(con) .Internal(flush(con))

truncate <- function(con, ...) UseMethod("truncate")

truncate.connection <- function(con, ...) {
    if (!isOpen(con))
        stop("can only truncate an open connection")
    .Internal(truncate(con))
}

sys.parents <- function() .Internal(sys.parents())

sys.status <- function()
    list(sys.calls = sys.calls(), sys.parents = sys.parents(), sys.frames = sys.frames())

setTimeLimit <- function(cpu = Inf, elapsed = Inf, transient = FALSE)
    .Internal(setTimeLimit(cpu, elapsed, transient))

setSessionTimeLimit <- function(cpu = Inf, elapsed = Inf)
    .Internal(setSessionTimeLimit(cpu, elapsed))

mem.maxNSize <- function(nsize = 0) .Internal(mem.maxNSize(nsize))

mem.maxVSize <- function(vsize = 0) .Internal(mem.maxVSize(vsize))

icuGetCollate <- function(type = c("actual", "valid")) {
    type <- match.arg(type)
    .Internal(icuGetCollate(match(type, c("actual", "valid"))))
}

icuSetCollate <- function(...) {
    list(...)
    .Internal(icuSetCollate())
}

browserText <- function(n = 1L) .Internal(browserText(n))

browserCondition <- function(n = 1L) .Internal(browserCondition(n))

browserSetDebug <- function(n = 1L) .Internal(browserSetDebug(n))

debuggingState <- function(on = NULL) .Internal(debugOnOff(on))

libcurlVersion <- function() .Internal(curlVersion())
